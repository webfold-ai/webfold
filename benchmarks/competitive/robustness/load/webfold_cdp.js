import http from 'k6/http';
import ws from 'k6/ws';
import { check } from 'k6';
import { Counter, Rate, Trend } from 'k6/metrics';

const PROFILE = __ENV.PROFILE || 'smoke';
const CDP_ENDPOINT = __ENV.CDP_ENDPOINT || 'ws://127.0.0.1:9222';
const FIXTURE_BASE = __ENV.FIXTURE_BASE || 'http://127.0.0.1:18080';
const SUMMARY_PATH = __ENV.K6_SUMMARY_PATH || 'summary.json';
const OP_TIMEOUT_MS = Number(__ENV.OP_TIMEOUT_MS || '5000');

// 429/503 must navigate and expose their bodies: HTTP status and CDP task
// completion are deliberately independent measurements.
const cases = [
  { name: 'ok', marker: 'WEBFOLD-FIXTURE-OK', status: 200, expectTask: true },
  { name: 'redirect', marker: 'WEBFOLD-FIXTURE-REDIRECT', status: 200, expectTask: true },
  { name: 'slow', marker: 'WEBFOLD-FIXTURE-SLOW', status: 200, expectTask: true },
  { name: 'malformed', marker: 'WEBFOLD-FIXTURE-MALFORMED', status: 200, expectTask: true },
  { name: 'rate429', marker: 'WEBFOLD-FIXTURE-429', status: 429, expectTask: true },
  { name: 'unavailable503', marker: 'WEBFOLD-FIXTURE-503', status: 503, expectTask: true },
  // A truncated response has no committed HTTP document response in CDP;
  // responseCode=0 is the explicit transport-failure sentinel.
  { name: 'truncated', marker: 'WEBFOLD-FIXTURE-TRUNCATED', status: 200, navigationStatus: 0, expectTask: false },
];

const cdpOperations = new Counter('cdp_operations');
const cdpTaskSuccess = new Counter('cdp_task_success');
const cdpTaskFailure = new Counter('cdp_task_failure');
const cdpTaskErrors = new Counter('cdp_task_errors');
const cdpProtocolErrors = new Counter('cdp_protocol_errors');
const cdpWsErrors = new Counter('cdp_ws_errors');
const cdpDuration = new Trend('cdp_operation_duration', true);
const contentAssertion = new Rate('content_assertion');
const expectedErrorAssertion = new Rate('expected_error_assertion');
const fixtureStatusAssertion = new Rate('fixture_status_assertion');
const navigationStatusAssertion = new Rate('navigation_status_assertion');
const taskExpectation = new Rate('task_expectation');

function scenarios(profile) {
  if (profile === 'smoke') return { smoke: { executor: 'per-vu-iterations', vus: 2, iterations: 7, maxDuration: '30s', tags: { phase: 'smoke' } } };
  if (profile === 'normal') return { normal: { executor: 'ramping-arrival-rate', startRate: 2, timeUnit: '1s', preAllocatedVUs: 8, maxVUs: 20, stages: [{ target: 4, duration: '15s' }, { target: 4, duration: '35s' }, { target: 0, duration: '15s' }], tags: { phase: 'normal' } } };
  if (profile === 'spike') return { spike: { executor: 'ramping-arrival-rate', startRate: 2, timeUnit: '1s', preAllocatedVUs: 12, maxVUs: 40, stages: [{ target: 2, duration: '10s' }, { target: 16, duration: '15s' }, { target: 2, duration: '25s' }], tags: { phase: 'spike' } } };
  if (profile === 'stability') return { stability: { executor: 'constant-arrival-rate', rate: 4, timeUnit: '1s', duration: '75s', preAllocatedVUs: 8, maxVUs: 20, tags: { phase: 'stability' } } };
  if (profile === 'recovery') return {
    baseline: { executor: 'constant-arrival-rate', rate: 2, timeUnit: '1s', duration: '15s', preAllocatedVUs: 5, maxVUs: 10, tags: { phase: 'baseline' } },
    overload: { executor: 'constant-arrival-rate', startTime: '15s', rate: 16, timeUnit: '1s', duration: '15s', preAllocatedVUs: 16, maxVUs: 40, tags: { phase: 'overload' } },
    recovery: { executor: 'constant-arrival-rate', startTime: '30s', rate: 2, timeUnit: '1s', duration: '35s', preAllocatedVUs: 5, maxVUs: 10, tags: { phase: 'recovery' } },
  };
  if (profile === 'full-soak') return { full_soak: { executor: 'constant-arrival-rate', rate: 4, timeUnit: '1s', duration: '2h', preAllocatedVUs: 8, maxVUs: 20, tags: { phase: 'full-soak' } } };
  throw new Error(`unknown PROFILE=${profile}`);
}

export const options = {
  scenarios: scenarios(PROFILE),
  thresholds: {
    // Checks do not affect k6 exit status; thresholds make every requirement fatal.
    cdp_operations: ['count>0'], task_expectation: ['rate==1'], content_assertion: ['rate==1'],
    expected_error_assertion: ['rate==1'], fixture_status_assertion: ['rate==1'],
    navigation_status_assertion: ['rate==1'],
    cdp_operation_duration: ['p(95)<2500'], cdp_ws_errors: ['count==0'],
    cdp_protocol_errors: ['count==0'], dropped_iterations: ['count==0'],
    'task_expectation{phase:recovery}': ['rate==1'],
    'cdp_operation_duration{phase:recovery}': ['p(95)<2500'],
  },
};

function executeCdp(testCase) {
  const result = { taskSuccess: false, errorSeen: false, marker: '', navigateResponse: false, responseCode: 0, durationMs: 0 };
  const start = Date.now();
  const response = ws.connect(CDP_ENDPOINT, { tags: { transport: 'webfold-cdp' } }, function (socket) {
    let targetId = null;
    let done = false;
    let closeRequested = false;
    const send = (id, method, params) => socket.send(JSON.stringify({ id, method, params }));
    const close = () => { if (!done) { done = true; socket.close(); } };
    const closeTarget = () => {
      if (targetId && !closeRequested) { closeRequested = true; send(4, 'Target.closeTarget', { targetId }); }
      else close();
    };
    socket.on('open', () => send(1, 'Target.createTarget', { url: 'about:blank' }));
    socket.on('message', (data) => {
      let message;
      try { message = JSON.parse(data); } catch (_) { cdpProtocolErrors.add(1); result.errorSeen = true; close(); return; }
      if (!Object.prototype.hasOwnProperty.call(message, 'id')) return;
      if (message.error) { cdpTaskErrors.add(1); result.errorSeen = true; closeTarget(); return; }
      if (message.id === 1) {
        targetId = message.result && message.result.targetId;
        if (!targetId) { cdpProtocolErrors.add(1); result.errorSeen = true; close(); return; }
        send(2, 'Page.navigate', { url: `${FIXTURE_BASE}/${testCase.name}?vu=${__VU}&iter=${__ITER}` });
      } else if (message.id === 2) {
        result.navigateResponse = true;
        result.responseCode = Number((message.result && message.result.responseCode) || 0);
        send(3, 'Runtime.evaluate', { expression: 'document.querySelector("#marker").textContent', returnByValue: true });
      } else if (message.id === 3) {
        result.marker = String((message.result && message.result.result && message.result.result.value) || '');
        result.taskSuccess = result.marker === testCase.marker;
        closeTarget();
      } else if (message.id === 4) close();
    });
    socket.on('error', (error) => { if (String(error.error()) !== 'websocket: close sent') { cdpWsErrors.add(1); result.errorSeen = true; } });
    socket.setTimeout(() => { result.errorSeen = true; closeTarget(); }, OP_TIMEOUT_MS);
  });
  check(response, { 'CDP upgraded to WebSocket': (r) => r && r.status === 101 });
  result.durationMs = Date.now() - start;
  return result;
}

export default function () {
  const testCase = cases[(__ITER + __VU) % cases.length];
  const result = executeCdp(testCase);
  const tags = { fixture_case: testCase.name, expected_http_status: String(testCase.status) };
  cdpDuration.add(result.durationMs, tags);
  if (result.navigateResponse) cdpOperations.add(1, tags);
  if (result.taskSuccess) cdpTaskSuccess.add(1, tags); else cdpTaskFailure.add(1, tags);
  taskExpectation.add(result.taskSuccess === testCase.expectTask ? 1 : 0, tags);
  if (testCase.expectTask) contentAssertion.add(result.marker === testCase.marker ? 1 : 0, tags);
  else expectedErrorAssertion.add(result.errorSeen ? 1 : 0, tags);
  navigationStatusAssertion.add(result.responseCode === (testCase.navigationStatus ?? testCase.status) ? 1 : 0, tags);
  const audit = http.get(`${FIXTURE_BASE}/audit/${testCase.name}?vu=${__VU}&iter=${__ITER}`, { tags: { role: 'fixture-audit' }, timeout: '2s' });
  let actualStatus = -1;
  try { actualStatus = JSON.parse(audit.body).latest.status; } catch (_) {}
  fixtureStatusAssertion.add(actualStatus === testCase.status ? 1 : 0, tags);
}

export function handleSummary(data) {
  const metadata = {
    schema: 1, generated_utc: __ENV.WORKLOAD_UTC || 'UNSET', profile: PROFILE,
    cdp_endpoint: CDP_ENDPOINT, fixture_base: FIXTURE_BASE,
    webfold_git_revision: __ENV.WEBFOLD_GIT_REV || 'UNSET',
    webfold_binary_sha256: __ENV.WEBFOLD_BIN_SHA256 || 'UNSET',
    k6_version: __ENV.K6_VERSION || 'UNSET', invocation: __ENV.RUN_ARGUMENTS || 'UNSET',
  };
  return { [SUMMARY_PATH]: JSON.stringify({ metadata, metrics: data.metrics, root_group: data.root_group }, null, 2) };
}
