# Agent rules for the AT-SPI2 desktop faces

Behavioral rules for an agent driving this backend through any face (the MCP server, `cua-adapter`
or `atspi-ego-lite`). The mechanics are in the README; this file says how to use them.

The verification levels, safety gate, execution incidents, fast-action bursts and the rules file
itself are adapted from the ideas in [google/artemis](https://github.com/google/artemis)
(Apache-2.0), which targets Android. No code from it is used here. Its screenshot, OCR and
planner-loop ideas do not apply to a structural desktop backend and are not reproduced.

## 1. Observe before you act

- Every act names the `revision` of the observation its handle came from. Observe again whenever the
  desktop may have changed: after any performed act, after a refusal, and before a new task step.
- Do not retry the same handle after `stale_handle`, `unknown_handle` or `revision_mismatch`.
  Re-observe, then find the element in the new observation.

## 2. Read the refusal code and act on it

| code | what it means | what to do |
| --- | --- | --- |
| `stale_handle`, `unknown_handle`, `revision_mismatch` | the element or the observation moved on | re-observe and choose again |
| `safety_gate` | the element is not on screen, a key target is not focused, or the window cannot receive synthesized input | fix the state the reason names (or give up on that target). Do not retry unchanged |
| `unsupported_action` | this element does not offer that kind here | choose another offer, or say the action is not available |
| `disabled_element` | the element is insensitive | treat it as unavailable right now |
| `out_of_scope`, `cross_session` | the target is outside what this session may drive | stop. Do not widen the allowlist to get around it |
| `actuation_failed` | the mechanism failed or is missing on this host, and a side effect may or may not have happened | re-observe before anything else; then check `session_log` |

## 3. Prefer the accessibility path

Use `click`, `perform`, `fill`, `setvalue` and `select` before `key`, `scroll` and `drag`. The HID
kinds synthesize real input that lands wherever the pointer or focus is. They are a fallback for
what no accessibility interface can carry, not a shortcut.

To type into a field, `focus` it first (an accessibility call), check the strict result shows the
focused state, and then use `key` on the element from the observation `focus` returned. A `key`
on an element that does not have focus is refused as `safety_gate`, and is never sent elsewhere.

## 4. Verify what matters

- Use `verify: "strict"` for any write whose outcome you will report to a person.
- Report success only on `passed: true`. `passed: null` (`evidence-only`) means no check applied,
  and `passed: false` means the check failed or could not be made.
- For `fill` and `setvalue`, a `final` readback is enough to confirm the text landed. Text longer
  than 200 characters cannot be read back in full, so use the evidence instead.

## 5. Bursts are for transient UI only

- Use `act_burst` (or `burst`) only when a round trip per step would miss the moment: a menu that
  closes on its own, a dialog that auto-dismisses.
- Keep it short. The limit is 8 steps, and a longer plan should be observed between steps.
- Keep `stop_on_failure` at its default of true unless the steps are independent. Afterwards, read
  every step's `status` and the final observation before you continue.

## 6. Use the audit trail

After any refusal, call `session_log` before deciding what to try next. It shows the open incidents
(refusals and failures not yet followed by a performed act) and the act that closed each one.
Do not repeat an act that already failed in a way the log shows you have tried.

## 7. Keep the scope and the blast radius small

- Allowlist only the application the task names. There is no whole-desktop mode, and none should
  be simulated by listing many applications.
- Deny destructive controls the task does not need. Pass `deny` fragments such as `send`, `delete`,
  `purchase` or `remove` when observing, so those elements stay visible but cannot be acted on.
- Synthesized input (`key`, `scroll`, `drag`) reaches whatever has focus. Confirm the target is the
  one you mean before sending it, and keep chords to the names in the README table.

## 8. Mind the budgets

Under `atspi-ego-lite`, every act and every burst step counts against the per-second and lifetime
caps. A burst that would overrun a cap is refused whole, so a plan that needs more room should be
split across observations rather than retried.
