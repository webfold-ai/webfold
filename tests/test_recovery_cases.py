import copy
import json
from pathlib import Path
import sys
import unittest


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "corpus_review"))
import check_recovery_cases as recovery  # noqa: E402


CONTRACTS = ROOT / "benchmarks/review/repairs/recovery-wave1/contracts.json"
RESULTS = ROOT / "benchmarks/review/repairs/recovery-wave1/sweep/results.json"


class RecoveryContractsTests(unittest.TestCase):
    def test_frozen_membership_is_exactly_original_remaining_47(self):
        report = recovery.validate(ROOT, CONTRACTS, RESULTS)
        self.assertEqual(report["original_remaining_count"], 47)
        self.assertEqual(len(report["cases"]), 47)
        self.assertEqual(report["verified_requested_content"], 0)
        self.assertFalse(report["zero_unresolved_target_met"])

    def test_established_contracts_retain_substantive_target_facts(self):
        contract = json.loads(CONTRACTS.read_text())
        by_id = {case["id"]: case for case in contract["cases"]}
        for case_id in ("39", "107", "155", "197", "295", "345", "350", "457", "469", "583", "622", "865", "977"):
            with self.subTest(case_id=case_id):
                case = by_id[case_id]
                self.assertEqual(case["contract_status"], "established")
                self.assertGreaterEqual(len(case["required"]), 2)
                self.assertTrue(all(fact.get("value") for fact in case["required"]))
        self.assertIn("short_body_exception", by_id["155"])

    def test_case39_saved_observation_contains_properties_and_events(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "39")
        html = (ROOT / "benchmarks/review/repairs/empty-fresh1/root/frames/0039/after.html").read_text()
        visible = (ROOT / "benchmarks/review/repairs/empty-fresh1/root/frames/0039/visible.txt").read_text()
        markdown = (ROOT / "benchmarks/review/repairs/empty-fresh1/root/frames/0039/after-visible.txt").read_text()
        assessment = recovery.assess_content(case, {"rendered_html": html, "visible_text": visible, "markdown": markdown})
        self.assertTrue(assessment["satisfied"], assessment["failures"])
        self.assertIn("No Preview", html)
        self.assertNotIn("No Preview", visible)

    def test_rendered_contract_requires_markdown_and_captured_document(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "39")
        html = (ROOT / "benchmarks/review/repairs/empty-fresh1/root/frames/0039/after.html").read_text()
        visible = (ROOT / "benchmarks/review/repairs/empty-fresh1/root/frames/0039/visible.txt").read_text()
        result = recovery.assess_content(case, {"rendered_html": html, "visible_text": visible, "markdown": "# Timepicker"})
        self.assertFalse(result["satisfied"])
        self.assertTrue(result["failures"])

    def test_removing_all_required_facts_invalidates_contract(self):
        contract = json.loads(CONTRACTS.read_text())
        mutated = copy.deepcopy(contract)
        case = next(row for row in mutated["cases"] if row["id"] == "39")
        case["required"] = []
        with self.assertRaisesRegex(ValueError, "substantive required facts"):
            recovery.validate_contract_document(ROOT, mutated)

    def test_unestablished_contract_cannot_close_even_with_matching_text(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["contract_status"] == "unestablished")
        classification = recovery.classify_contract(case, {"markdown": "arbitrary complete-looking body"})
        self.assertEqual(classification, "unestablished_contract")

    def test_unicode_body_facts_are_matchable(self):
        case = {"contract_status": "established", "evidence_mode": "rendered_snapshot",
                "required": [{"name": "ecosystem", "value": "起業家と投資家", "surfaces": ["markdown", "visible_text"]}],
                "forbidden": []}
        result = recovery.assess_content(case, {"markdown": "起業家と投資家によるクラウドファウンディング・エコシステム", "visible_text": "起業家と投資家"})
        self.assertTrue(result["satisfied"], result["failures"])

    def test_markdown_link_anchor_does_not_break_adjacent_body_fact(self):
        case = {"contract_status": "established", "evidence_mode": "rendered_snapshot",
                "required": [{"name": "argument", "value": "floating_ip_id: ID of floating IP resource",
                              "surfaces": ["markdown", "visible_text", "rendered_html"]}],
                "forbidden": []}
        text = "[`floating_ip_id`](#floating_ip_id-1): ID of floating IP resource"
        result = recovery.assess_content(case, {"markdown": text, "visible_text": text, "rendered_html": text})
        self.assertTrue(result["satisfied"], result["failures"])

    def test_extended_contracts_match_saved_rendered_capture_and_markdown(self):
        contract = json.loads(CONTRACTS.read_text())
        by_id = {case["id"]: case for case in contract["cases"]}
        extended = {"107", "232", "341", "644", "698", "738", "742", "865", "897", "916"}
        for case_id in extended:
            with self.subTest(case_id=case_id):
                case = by_id[case_id]
                self.assertEqual(case["contract_status"], "established")
                evidence = case["observation_evidence"]
                surfaces = {
                    name: recovery._descriptor_bytes(ROOT, descriptor).decode("utf-8")
                    for name, descriptor in evidence.items() if name != "screenshot"
                }
                if case.get("observation_kind") == "independent_browser_capture":
                    failures = recovery._assess_independent_capture(case, surfaces)
                    self.assertFalse(failures, failures)
                else:
                    assessment = recovery.assess_content(case, surfaces)
                    self.assertTrue(assessment["satisfied"], assessment["failures"])

    def test_case107_complete_english_locale_variant_matches_live_retry(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "107")
        base = ROOT / "benchmarks/review/repairs/recovery-wave1/render-retries-v2/cases/107"
        payload = json.loads((base / "cli.json").read_text())
        surfaces = {"markdown": (base / "markdown.md").read_text(),
                    "visible_text": payload["snapshot"]["text"],
                    "rendered_html": payload["snapshot"]["html"]}
        result = recovery.assess_content(case, surfaces)
        self.assertTrue(result["satisfied"], result["failures"])

    def test_case865_contract_is_finite_observed_catalogue_sample(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "865")
        values = {fact["name"]: fact["value"] for fact in case["required"]}
        self.assertEqual(values["listed_product_1"], "KOLDER KADDY 4CP NEOPRENE")
        self.assertEqual(values["price_1"], "$2.15")
        self.assertEqual(len(case["required"]), 7)
        self.assertIn("does not claim the full 372-item catalog", case["notes"])
        self.assertNotIn("372 PRODUCTS", [fact["value"] for fact in case["required"]])

    def test_case345_body_matches_but_related_star_map_scope_is_rejected(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "345")
        evidence = {name: recovery._descriptor_bytes(ROOT, value).decode("utf-8")
                    for name, value in case["observation_evidence"].items()}
        target_only = copy.deepcopy(case)
        target_only["forbidden"] = []
        self.assertTrue(recovery.assess_content(target_only, evidence)["satisfied"])
        actual = json.loads((ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v2/report.json").read_text())
        result = next(row for row in actual["cases"] if row["id"] == "345")
        self.assertEqual(result["status"], "rejected")
        self.assertTrue(any("related-star-map-card-section" in reason for reason in result["reasons"]))
        self.assertIn("member-only", next(row for row in contract["cases"] if row["id"] == "953")["unestablished_reason"])

    def test_case742_preserves_missing_literal_fy2026_action_label(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "742")
        result = json.loads((ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v2/results.json").read_text())
        row = result["cases"]["742"]
        surfaces, missing = recovery._case_surfaces(ROOT, row, case)
        self.assertFalse(missing, missing)
        target_only = copy.deepcopy(case)
        target_only["forbidden"] = []
        self.assertFalse(recovery.assess_content(target_only, surfaces)["satisfied"])
        self.assertIn("Click Here for FY 2026 IL Documentation", surfaces["visible_text"])
        self.assertNotIn("Click Here for FY 2026 IL Documentation", surfaces["markdown"])
        actual = recovery.assess_content(case, surfaces)
        self.assertIn("fy2026_document_action_label", actual["failures"][0])
        final_results = ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-final/results.json"
        latest = json.loads(final_results.read_text())
        latest_surfaces, latest_missing = recovery._case_surfaces(ROOT, latest["cases"]["742"], case)
        self.assertFalse(latest_missing, latest_missing)
        self.assertTrue(recovery.assess_content(case, latest_surfaces)["satisfied"])
        latest_report = recovery._validate_results_document(ROOT, json.loads(CONTRACTS.read_text()), latest)
        latest_row = next(row for row in latest_report["cases"] if row["id"] == "742")
        self.assertEqual(latest_row["status"], "verified_requested_content")

    def test_case350_contract_is_all_ten_ordered_observed_panels(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "350")
        reference = json.loads((ROOT / "benchmarks/review/repairs/recovery-wave1/reference/350-opened-panels.json").read_text())
        self.assertEqual(len(case["disclosure_contract"]), 10)
        self.assertFalse(recovery._assess_opened_panels(case, reference))
        mutated = copy.deepcopy(reference)
        mutated["opened"][5], mutated["opened"][6] = mutated["opened"][6], mutated["opened"][5]
        self.assertTrue(recovery._assess_opened_panels(case, mutated))
        self.assertEqual(case["observation_kind"], "independent_disclosure_capture")
        self.assertTrue(all("markdown" in fact["surfaces"] for fact in case["required"]))
        url = case["requested_url"]
        disclosures = []
        markdown_parts = []
        bundle = f"=== document 0 url={url} ===\n<html></html>\n"
        for panel in case["disclosure_contract"]:
            body = f"<div>{panel['heading']} {panel['body_fact']}</div>"
            disclosures.append({**panel, "url": url, "html": body,
                                "text": f"{panel['heading']} {panel['body_fact']}"})
            markdown_parts.append(f"{panel['heading']} The answer provides this detail: {panel['body_fact']}")
            bundle += f"=== document {len(disclosures)} url={url} ===\n{body}\n"
        markdown = "\n".join(markdown_parts)
        snapshot = {"requested_url": url, "final_url": url, "state": "Rendered", "html": "<html></html>",
                    "text": "", "frames": [], "disclosures": disclosures, "disclosures_clicked": 10}
        payload = {"snapshot": snapshot, "markdown": markdown, "action_budget": 11, "actions_remaining": 0}
        row = {"stdout": recovery._inline_descriptor(markdown),
               "full_cli_json": recovery._inline_descriptor(json.dumps(payload)),
               "rendered_source": recovery._inline_descriptor(bundle),
               "observed_dom": recovery._inline_descriptor(bundle), "final_url": url}
        surfaces, missing = recovery._case_surfaces(ROOT, row, case)
        self.assertFalse(missing, missing)
        self.assertTrue(recovery.assess_content(case, surfaces)["satisfied"])
        reordered_payload = copy.deepcopy(payload)
        reordered_payload["markdown"] = "\n".join(reversed(markdown_parts))
        reordered_row = dict(row)
        reordered_row["stdout"] = recovery._inline_descriptor(reordered_payload["markdown"])
        reordered_row["full_cli_json"] = recovery._inline_descriptor(json.dumps(reordered_payload))
        _, missing = recovery._case_surfaces(ROOT, reordered_row, case)
        self.assertTrue(any("heading/body order" in item for item in missing))
        snapshot["disclosures_clicked"] = 9
        row["full_cli_json"] = recovery._inline_descriptor(json.dumps(payload))
        _, missing = recovery._case_surfaces(ROOT, row, case)
        self.assertIn("snapshot disclosure click count differs from contract", missing)

        # Exercise the emitted render-v3 bundle markers and punctuation/newline
        # normalization against the actual saved 350 retry and 341 scroll run.
        merged = json.loads((ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3/results.json").read_text())
        full_contract = json.loads(CONTRACTS.read_text())
        for case_id in ("341", "350"):
            with self.subTest(render_v3_case=case_id):
                actual_case = next(item for item in full_contract["cases"] if item["id"] == case_id)
                actual_row = merged["cases"][case_id]
                actual_surfaces, actual_missing = recovery._case_surfaces(ROOT, actual_row, actual_case)
                self.assertFalse(actual_missing, actual_missing)
                self.assertTrue(recovery.assess_content(actual_case, actual_surfaces)["satisfied"])
                self.assertEqual(actual_row["action_budget"], 17 if case_id == "341" else 11)
                self.assertEqual(actual_row["actions_remaining"], 0)

    def test_case469_requires_all_textual_question_options_and_final_materials(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "469")
        facts = {fact["name"]: fact["value"] for fact in case["required"]}
        self.assertEqual(sum(name.endswith("_stem") for name in facts), 30)
        self.assertEqual(sum(name.endswith("_all_choices") for name in facts), 29)
        self.assertIn("q32_elevation", facts)
        self.assertIn("q32_effects", facts)
        surfaces = {name: recovery._descriptor_bytes(ROOT, value).decode("utf-8")
                    for name, value in case["observation_evidence"].items() if name != "screenshot"}
        self.assertFalse(recovery._assess_independent_capture(case, surfaces))
        self.assertEqual(case["observation_kind"], "independent_browser_capture")

    def test_case583_metrics_are_grounded_in_independent_page_capture(self):
        contract = json.loads(CONTRACTS.read_text())
        case = next(row for row in contract["cases"] if row["id"] == "583")
        names = {fact["name"] for fact in case["required"]}
        self.assertTrue({"period", "global_rank", "country_rank", "category_rank", "bounce_rate",
                         "pages_per_visit", "average_duration", "last_month_change", "estimate_disclaimer"}.issubset(names))
        surfaces = {name: recovery._descriptor_bytes(ROOT, value).decode("utf-8")
                    for name, value in case["observation_evidence"].items() if name != "screenshot"}
        self.assertFalse(recovery._assess_independent_capture(case, surfaces))
        self.assertIn("not independent metric accuracy", case["notes"])

    def test_native_977_reports_content_without_claiming_unobserved_final_route(self):
        contracts = json.loads(CONTRACTS.read_text())
        results_path = ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3/results.json"
        results = json.loads(results_path.read_text())
        native_path = ROOT / "benchmarks/review/repairs/recovery-wave1/next-native-review/cases/0977/result-row.json"
        native = json.loads(native_path.read_text())
        native["runtime_pin_id"] = "render-v3"
        results["cases"]["977"] = native
        report = recovery._validate_results_document(ROOT, contracts, results)
        row = next(item for item in report["cases"] if item["id"] == "977")
        self.assertNotIn("full_cli_json", native)
        self.assertEqual(row["content_assessment"], "satisfied")
        self.assertEqual(row["status"], "unavailable")
        self.assertTrue(any("final URL" in reason for reason in row["reasons"]))
        self.assertNotEqual(row["status"], "verified_requested_content")

    def _native_trace_fixture(self):
        import hashlib
        page = b'<html><meta spec-url="https://api.example.test/openapi.json"></html>'
        spec = json.dumps({"openapi": "3.0.0", "paths": {
            "/transports/{uid}/": {"get": {"tags": ["Transports"],
                "operationId": "readTransport", "parameters": [
                    {"name": "remote_id", "in": "path"}, {"name": "lookup_field", "in": "query"}],
                "responses": {"200": {"content": {"application/json": {"schema": {"$ref": "#/components/schemas/RetrievedTransport"}}}}}}},
            "/other/": {"get": {"operationId": "otherOperation"}}},
            "components": {"schemas": {
                "RetrievedTransport": {"allOf": [{"$ref": "#/components/schemas/Transport"}]},
                "Transport": {"properties": {"messages": {"type": "array", "items": {"$ref": "#/components/schemas/TransportMessage"}}}},
                "TransportMessage": {"type": "object"}}}}, separators=(",", ":"))
        spec_bytes = spec.encode()
        url = "https://www.dashdoc.eu/api/v4/docs/#tag/Transports/operation/readTransport"
        page_url = "https://www.dashdoc.eu/api/v4/docs/"
        spec_url = "https://api.example.test/openapi.json"
        selected = {"tag": "Transports", "operation_id": "readTransport", "method": "GET", "path": "/transports/{uid}/"}
        markdown = "GET /transports/{uid}/ readTransport RetrievedTransport lookup_field remote_id specify lookup_field=remote_id TransportMessage"
        payload = {
            "schema": "webfold.native-acquisition-trace.v1", "requested_url": url,
            "initial_request_url": page_url, "selector_fragment": "tag/Transports/operation/readTransport",
            "final_url": page_url, "action_budget": 2, "actions_remaining": 0,
            "outcome": {"strategy": "openapi_then_dom_navigation", "markdown": markdown},
            "selected_operation": selected,
            "observations": {
                "page": {"request_url": page_url, "effective_url": page_url, "status": 200,
                         "headers": [["Content-Type", "text/html; charset=utf-8"]], "body_encoding": "hex",
                         "body_bytes": len(page), "body_hex": page.hex()},
                "openapi": {"request_url": spec_url, "effective_url": spec_url, "status": 200,
                            "headers": [["Content-Type", "application/json"]], "body_encoding": "hex",
                            "body_bytes": len(spec_bytes), "body_hex": spec_bytes.hex()},
                "headless": None}}
        payload_raw = json.dumps(payload, separators=(",", ":")).encode()
        def descriptor(raw):
            return {"inline": raw.decode(), "bytes": len(raw), "sha256": hashlib.sha256(raw).hexdigest()}
        trace_contract = {
            "initial_request_url": page_url, "selector_fragment": payload["selector_fragment"],
            "page": {"request_url": page_url, "effective_url": page_url, "status": 200, "media_type": "text/html"},
            "openapi": {"request_url": spec_url, "effective_url": spec_url, "status": 200, "media_type": "application/json"},
            "selected_operation": selected, "action_budget": 2, "actions_remaining": 0,
            "outcome_strategy": "openapi_then_dom_navigation"}
        case = {"id": "977", "requested_url": url, "contract_status": "established", "evidence_mode": "http_native_trace",
                "native_trace_contract": trace_contract,
                "native_openapi_check": {"operation": {"path": "/transports/{uid}/", "method": "get", "operation_id": "readTransport", "tag": "Transports"},
                    "parameters": [{"in": "path", "name": "remote_id"}, {"in": "query", "name": "lookup_field"}],
                    "response_schema_ref": "#/components/schemas/RetrievedTransport", "retrieved_schema": "RetrievedTransport",
                    "transport_schema_ref": "#/components/schemas/Transport", "message_schema_ref": "#/components/schemas/TransportMessage"},
                "required": [{"name": "path", "value": "GET /transports/{uid}/", "surfaces": ["markdown"]},
                    {"name": "operation", "value": "readTransport", "surfaces": ["markdown", "source:openapi_json"]},
                    {"name": "response", "value": "RetrievedTransport", "surfaces": ["markdown", "source:openapi_json"]}], "forbidden": []}
        stdout = descriptor(payload_raw)
        receipt = {"requested_url": url, "command": ["webfold", "scrape", url], "exit_code": 0,
                   "binary": {"sha256": "a"*64, "source_set_sha256": "b"*64, "source_archive_sha256": "c"*64}, "stdout": stdout}
        row = {"id": "977", "requested_url": url, "initial_request_url": page_url, "final_url": page_url,
               "command": receipt["command"], "exit_code": 0, "process_timeout": False,
               "binary_sha256": "a"*64, "source_set_sha256": "b"*64, "source_archive_sha256": "c"*64,
               "stdout": stdout, "native_cli_json": descriptor(payload_raw),
               "markdown": descriptor(markdown.encode()),
               "runtime_receipt": descriptor(json.dumps(receipt, separators=(",", ":")).encode()),
               "source_bodies": {"page_html": descriptor(page), "openapi_json": descriptor(spec_bytes)}}
        return case, row

    def test_native_trace_requires_body_and_route_bound_to_actual_json(self):
        case, row = self._native_trace_fixture()
        surfaces, missing = recovery._case_surfaces(ROOT, row, case)
        self.assertFalse(missing, missing)
        self.assertTrue(recovery.assess_content(case, surfaces)["satisfied"])

        mutants = []
        forged = copy.deepcopy(row); forged["final_url"] = case["requested_url"]; mutants.append(("fragment-forged final URL", forged))
        missing_url = copy.deepcopy(row); payload = json.loads(recovery._artifact_surface(ROOT, missing_url, "native_cli_json")); payload["observations"]["page"]["effective_url"] = None; payload["final_url"] = None
        raw = json.dumps(payload, separators=(",", ":")); d = recovery._inline_descriptor(raw); missing_url["native_cli_json"] = d; missing_url["stdout"] = d
        receipt = json.loads(recovery._artifact_surface(ROOT, missing_url, "runtime_receipt")); receipt["stdout"] = d; missing_url["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":"))); missing_url["final_url"] = None; mutants.append(("missing effective URL", missing_url))
        bad_fragment = copy.deepcopy(row); payload = json.loads(recovery._artifact_surface(ROOT, bad_fragment, "native_cli_json")); payload["selector_fragment"] = "forged"; raw = json.dumps(payload, separators=(",", ":")); d = recovery._inline_descriptor(raw); bad_fragment["native_cli_json"] = d; bad_fragment["stdout"] = d; receipt = json.loads(recovery._artifact_surface(ROOT, bad_fragment, "runtime_receipt")); receipt["stdout"] = d; bad_fragment["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":"))); mutants.append(("selector fragment", bad_fragment))
        missing_body = copy.deepcopy(row); missing_body["source_bodies"].pop("openapi_json"); mutants.append(("missing trace source body", missing_body))
        wrong_body = copy.deepcopy(row); wrong_body["source_bodies"]["page_html"] = recovery._inline_descriptor("forged page body"); mutants.append(("mismatched source body", wrong_body))
        wrong_op = copy.deepcopy(row); payload = json.loads(recovery._artifact_surface(ROOT, wrong_op, "native_cli_json")); payload["selected_operation"]["operation_id"] = "otherOperation"; raw = json.dumps(payload, separators=(",", ":")); d = recovery._inline_descriptor(raw); wrong_op["native_cli_json"] = d; wrong_op["stdout"] = d; receipt = json.loads(recovery._artifact_surface(ROOT, wrong_op, "runtime_receipt")); receipt["stdout"] = d; wrong_op["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":"))); mutants.append(("wrong selected operation", wrong_op))
        wrong_strategy = copy.deepcopy(row); payload = json.loads(recovery._artifact_surface(ROOT, wrong_strategy, "native_cli_json")); payload["outcome"]["strategy"] = "dom_navigation"; raw = json.dumps(payload, separators=(",", ":")); d = recovery._inline_descriptor(raw); wrong_strategy["native_cli_json"] = d; wrong_strategy["stdout"] = d; receipt = json.loads(recovery._artifact_surface(ROOT, wrong_strategy, "runtime_receipt")); receipt["stdout"] = d; wrong_strategy["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":"))); mutants.append(("headless strategy with forged selected operation", wrong_strategy))
        over_remaining = copy.deepcopy(row); payload = json.loads(recovery._artifact_surface(ROOT, over_remaining, "native_cli_json")); payload["actions_remaining"] = 1; raw = json.dumps(payload, separators=(",", ":")); d = recovery._inline_descriptor(raw); over_remaining["native_cli_json"] = d; over_remaining["stdout"] = d; receipt = json.loads(recovery._artifact_surface(ROOT, over_remaining, "runtime_receipt")); receipt["stdout"] = d; over_remaining["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":"))); mutants.append(("actions_remaining mutation", over_remaining))
        for label, mutant in mutants:
            with self.subTest(mutant=label):
                _, failures = recovery._validate_native_trace(ROOT, mutant, case)
                self.assertTrue(failures, label)

    def test_native_trace_result_surfaces_do_not_confuse_json_stdout_with_markdown(self):
        case, row = self._native_trace_fixture()
        surfaces, missing = recovery._case_surfaces(ROOT, row, case)
        self.assertFalse(missing, missing)
        self.assertEqual(surfaces["markdown"], json.loads(recovery._artifact_surface(ROOT, row, "native_cli_json"))["outcome"]["markdown"])
        self.assertNotEqual(surfaces["markdown"], recovery._artifact_surface(ROOT, row, "native_cli_json"))

    def test_native_trace_binds_operation_tag_to_openapi_bytes(self):
        for malformed_tags in (["DifferentTag"], "Transports", None):
            with self.subTest(tags=malformed_tags):
                case, row = self._native_trace_fixture()
                payload = json.loads(recovery._artifact_surface(ROOT, row, "native_cli_json"))
                observed = payload["observations"]["openapi"]
                document = json.loads(bytes.fromhex(observed["body_hex"]))
                document["paths"]["/transports/{uid}/"]["get"]["tags"] = malformed_tags
                body = json.dumps(document, separators=(",", ":")).encode()
                observed["body_bytes"] = len(body)
                observed["body_hex"] = body.hex()
                row["source_bodies"]["openapi_json"] = recovery._inline_descriptor(body.decode())
                raw = json.dumps(payload, separators=(",", ":"))
                stdout = recovery._inline_descriptor(raw)
                row["native_cli_json"] = stdout
                row["stdout"] = stdout
                receipt = json.loads(recovery._artifact_surface(ROOT, row, "runtime_receipt"))
                receipt["stdout"] = stdout
                row["runtime_receipt"] = recovery._inline_descriptor(json.dumps(receipt, separators=(",", ":")))
                _, failures = recovery._validate_native_trace(ROOT, row, case)
                self.assertIn("selected OpenAPI operation tag differs", failures)

    def test_native_trace_required_facts_must_be_present_in_each_declared_surface(self):
        case, _ = self._native_trace_fixture()
        surfaces = {"markdown": "GET /transports/{uid}/ readTransport RetrievedTransport lookup_field remote_id specify lookup_field=remote_id TransportMessage",
                    "source:openapi_json": ""}
        result = recovery.assess_content(case, surfaces)
        self.assertFalse(result["satisfied"])
        self.assertTrue(any("operation" in failure for failure in result["failures"]))

    def test_case197_closes_only_track_document_metadata_with_capture_limits(self):
        contracts = ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3-native/contracts.json"
        results = ROOT / "benchmarks/review/repairs/recovery-wave1/cumulative-render-v3-native/results.json"
        contract = json.loads(contracts.read_text())
        case = next(item for item in contract["cases"] if item["id"] == "197")
        self.assertEqual(case["requested_url"], "https://nathandawe.lnk.to/windowkid-lostmyself-demo")
        self.assertEqual(case["final_url_policy"]["values"], ["https://soundcloud.com/nathandawe/nathan-dawe-x-window-kid-lost-myself"])
        self.assertIn("no audio, lyrics, or transcript claim", case["notes"])
        report = recovery.validate(ROOT, contracts, results)
        row = next(item for item in report["cases"] if item["id"] == "197")
        self.assertEqual(row["status"], "verified_requested_content")
        self.assertEqual(row["content_assessment"], "satisfied")

    def test_runtime_pin_verifies_receipt_archive_inventory_and_binary_identity(self):
        build_path = ROOT / "benchmarks/review/repairs/recovery-wave1/render-v2/build.json"
        archive_path = ROOT / "benchmarks/review/repairs/recovery-wave1/render-v2/sources.zip"
        def file_descriptor(path):
            raw = path.read_bytes()
            return {"path": path.relative_to(ROOT).as_posix(), "bytes": len(raw),
                    "sha256": recovery._sha(raw)}
        build = json.loads(build_path.read_text())
        pin = {"build_json": file_descriptor(build_path), "source_archive": file_descriptor(archive_path),
               "binary_sha256": build["binary"]["sha256"],
               "source_set_sha256": build["source"]["source_set_sha256"],
               "source_archive_sha256": build["source_archive_sha256"]}
        checked = recovery._validate_runtime_pin(ROOT, pin)
        self.assertEqual(checked["binary_sha256"], build["binary"]["sha256"])
        results = json.loads(RESULTS.read_text())
        row = results["cases"]["39"]
        row.update({"binary_sha256": checked["binary_sha256"],
                    "source_set_sha256": checked["source_set_sha256"],
                    "source_archive_sha256": checked["source_archive_sha256"],
                    "runtime_pin_id": "render-v2", "command": ["pinned-webfold", "scrape"],
                    "exit_code": 0, "process_timeout": False})
        results["runtime_pins"] = {"render-v2": pin}
        report = recovery._validate_results_document(ROOT, json.loads(CONTRACTS.read_text()), results)
        reasons = next(item["reasons"] for item in report["cases"] if item["id"] == "39")
        self.assertFalse(any("byte-verified build/source pin" in reason for reason in reasons))
        row["source_archive_sha256"] = "0" * 64
        report = recovery._validate_results_document(ROOT, json.loads(CONTRACTS.read_text()), results)
        reasons = next(item["reasons"] for item in report["cases"] if item["id"] == "39")
        self.assertIn("runtime row does not match one byte-verified build/source pin", reasons)
        altered = json.loads(build_path.read_text())
        first = next(iter(altered["source"]["source_hashes"]))
        altered["source"]["source_hashes"][first] = "0" * 64
        raw = json.dumps(altered).encode()
        pin["build_json"] = {"inline": raw.decode(), "bytes": len(raw), "sha256": recovery._sha(raw)}
        with self.assertRaisesRegex(ValueError, "canonical inventory"):
            recovery._validate_runtime_pin(ROOT, pin)


if __name__ == "__main__":
    unittest.main()
