#!/usr/bin/env python3
"""Compiling faults on the real Chromium acquisition path."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "src/crates/webfold-core/src/acquisition/browser.rs"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, default=ROOT / "benchmarks/review/repairs/recovery-wave1/browser-controls.json")
    parser.add_argument("--only", choices=("all", "disclosures", "scroll", "scope", "link-labels", "button-label", "delayed-scope"), default="all")
    args = parser.parse_args()
    args.receipt = args.receipt.resolve()
    logs = args.receipt.parent / "browser-control-logs"
    logs.mkdir(parents=True, exist_ok=True)
    clean = SOURCE.read_bytes()
    rows = []

    def run(label, test):
        command = ["cargo", "test", "--locked", "--test", "browser_acquisition_review", test, "--", "--exact", "--test-threads=1"]
        start = time.monotonic()
        result = subprocess.run(command, cwd=ROOT, capture_output=True, timeout=180)
        data = result.stdout + result.stderr
        log = logs / f"{label}.log"
        log.write_bytes(data)
        rows.append({"label": label, "command": command, "exit_code": result.returncode,
                     "wall_seconds": time.monotonic() - start,
                     "log": {"path": str(log.relative_to(ROOT)), "bytes": len(data),
                             "sha256": hashlib.sha256(data).hexdigest()}})
        return result

    test = "real_external_modules_frames_css_and_literal_code"
    mutations = [
        ("frames", b'    frame_ids(&tree["frameTree"], &mut ids, o.max_frames)?;',
         b'    frame_ids(&tree["frameTree"], &mut ids, o.max_frames)?;\n    ids.clear();', test),
        ("css", b"if(st.display==='none'||Number(st.opacity)===0)return '';",
         b"if(false)return '';", test),
        # "scripts" retired: webfold connects to a CDP endpoint and no longer
        # launches Chrome, so there is no launch flag to disable scripts with.
    ]
    # The authority fault uses a deliberately nonexistent executable. It can
    # reach launch rejection but cannot perform a private browser navigation.
    start = clean.index(b"fn permitted(")
    end = clean.index(b"async fn resolve(", start)
    mutations.append(("authority", clean[start:end],
                      b"fn permitted(_ip: IpAddr, _local: bool) -> bool { true }\n",
                      "production_private_authority_is_refused_before_the_browser_is_contacted"))
    mutations.append(("disclosures", b"          header.click();", b"          /* activation disabled by negative control */",
                      "exclusive_disclosures_are_captured_before_the_next_closes_them"))
    mutations.append(("scroll", b"          window.scrollBy({top:delta,left:0,behavior:'instant'});",
                      b"          /* viewport motion disabled by negative control */",
                      "actual_scrolling_reveals_intersection_body_and_consumes_shared_fuel"))
    mutations.append(("scope", b"  if(!OPTIONS.scope)return document.body?[document.body]:[];",
                      b"  if(true)return document.body?[document.body]:[];",
                      "explicit_document_scope_retains_order_and_only_contained_frames"))
    mutations.append(("link-labels", b"if(!OPTIONS.link_labels||", b"if(true||",
                      "public_link_labels_are_opt_in_and_never_private_form_values"))
    mutations.append(("link-privacy", b"||n.closest('form')", b"",
                      "public_link_labels_are_opt_in_and_never_private_form_values"))
    mutations.append(("button-label", b"  if(tag==='input'||tag==='button'){",
                      b"  if(tag==='button')return '';if(tag==='input'){",
                      "observed_button_link_children_preserve_css_and_aria_context"))
    mutations.append(("delayed-scope", b"  if(!matches.length)return [];",
                      b"  if(!matches.length)throw Error('document scope premature refusal');",
                      "delayed_selected_region_waits_for_actual_body_after_document_complete"))
    if args.only != "all":
        mutations = [item for item in mutations if item[0] == args.only or (
            args.only == "link-labels" and item[0] == "link-privacy"
        )]
    try:
        for label, old, new, named in mutations:
            assert clean.count(old) == 1, f"unique fault anchor missing: {label}"
            assert SOURCE.read_bytes() == clean
            assert run(label + "-before", named).returncode == 0
            SOURCE.write_bytes(clean.replace(old, new, 1))
            result = run(label + "-mutant", named)
            assert result.returncode == 101, f"fault did not fail tests: {label}"
            assert b"test result: FAILED" in result.stdout, f"fault did not compile: {label}"
            reached_assertion = b"assertion" in result.stdout or (
                label == "authority" and b"authority must fail first" in result.stdout
            ) or (label == "disclosures" and b"real disclosure activation must succeed" in result.stdout
            ) or (label == "scope" and b"real explicit document scope must acquire" in result.stdout
            ) or (label == "link-privacy" and b"ineligible label PRIVATE FORM BUTTON SENTINEL must remain omitted" in result.stdout
            ) or (label == "delayed-scope" and b"complete document must wait for its real asynchronously inserted selected region" in result.stdout)
            assert reached_assertion, f"fault failed before assertion: {label}"
            SOURCE.write_bytes(clean)
            assert run(label + "-restored", named).returncode == 0
    finally:
        SOURCE.write_bytes(clean)
    assert SOURCE.read_bytes() == clean
    receipt = {"grade": "tested", "source_sha256": hashlib.sha256(clean).hexdigest(),
               "controls": len(mutations), "restored_exactly": True, "runs": rows}
    args.receipt.write_text(json.dumps(receipt, indent=2) + "\n")
    print(f"PASS: {len(mutations)} real browser faults reached failing assertions; exact sources restored")


if __name__ == "__main__":
    main()
