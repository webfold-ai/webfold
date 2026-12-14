//! Offline tests of the diagnostics audits other than the byte-efficiency ones: each fails and
//! passes (or is populated and empty) on hand-built artifacts and metrics, and each reports an
//! error when the fact it needs was not gathered.

use crate::lighthouse::artifacts::{facts, Gap};
use crate::lighthouse::artifacts::{
    AnimatedElement, BfCacheFailure, ImageElement, LayoutShift, MainThreadTask, ResourceType,
    ScriptArtifact, UserTiming,
};
use crate::lighthouse::lantern::{MetricValue, Metrics};
use crate::lighthouse::{ScoreDisplayMode, Settings};

use super::tests::{page, request, rows, run, run_with};

fn metric(value: f64) -> MetricValue {
    MetricValue {
        value,
        simulated: true,
        ..MetricValue::default()
    }
}

fn metrics_with(edit: impl FnOnce(&mut Metrics)) -> Metrics {
    let mut metrics = Metrics::default();
    edit(&mut metrics);
    metrics
}

fn task(group: &'static str, url: Option<&str>, start_ms: f64, duration_ms: f64) -> MainThreadTask {
    MainThreadTask {
        start_ms,
        duration_ms,
        group,
        url: url.map(str::to_string),
        forced_reflow: false,
        ..Default::default()
    }
}

fn chrome_80() -> String {
    "Mozilla/5.0 (X11; Linux) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/80.0 Safari/537.36"
        .to_string()
}

// --- Main-thread audits -----------------------------------------------------------------------

#[test]
fn bootup_time_passes_on_a_light_load() {
    // 200 ms of script at the mobile slowdown of 4 is 800 ms: under the p10 of 1282 ms.
    let artifacts = page(|a| {
        a.main_thread_tasks.push(task(
            "scriptEvaluation",
            Some("https://example.com/app.js"),
            0.0,
            200.0,
        ));
    });
    let result = run("bootup-time", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.numeric_value, Some(800.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn bootup_time_fails_on_a_heavy_load() {
    // 2000 ms at 4x is 8000 ms: far past the median of 3500 ms.
    let artifacts = page(|a| {
        a.main_thread_tasks.push(task(
            "scriptEvaluation",
            Some("https://example.com/app.js"),
            0.0,
            2000.0,
        ));
    });
    let result = run("bootup-time", &artifacts);
    assert_eq!(result.score, Some(0.5));
}

#[test]
fn bootup_time_is_not_applicable_below_the_threshold() {
    // 10 ms at 4x is 40 ms: under the 50 ms threshold, so no URL is listed.
    let artifacts = page(|a| {
        a.main_thread_tasks.push(task(
            "scriptEvaluation",
            Some("https://example.com/app.js"),
            0.0,
            10.0,
        ));
    });
    let result = run("bootup-time", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
}

#[test]
fn bootup_time_errors_when_the_main_thread_was_not_gathered() {
    let artifacts = page(|a| {
        a.gaps
            .push(Gap::new(facts::MAIN_THREAD, "the engine recorded no tasks"))
    });
    let result = run("bootup-time", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn mainthread_work_passes_on_little_work_and_fails_on_much() {
    let light = page(|a| {
        a.main_thread_tasks
            .push(task("scriptEvaluation", None, 0.0, 100.0));
    });
    let light_metrics = metrics_with(|m| m.total_blocking_time = Some(metric(40.0)));
    let passed = run_with(
        "mainthread-work-breakdown",
        &light,
        &light_metrics,
        &Settings::default(),
    );
    assert_eq!(passed.score, Some(1.0));

    let heavy = page(|a| {
        a.main_thread_tasks
            .push(task("scriptEvaluation", None, 0.0, 1000.0));
    });
    let heavy_metrics = metrics_with(|m| m.total_blocking_time = Some(metric(1050.0)));
    let failed = run_with(
        "mainthread-work-breakdown",
        &heavy,
        &heavy_metrics,
        &Settings::default(),
    );
    // A blocking time of 1050 ms is a saving of that size, which fails the metricSavings score.
    assert_eq!(failed.score, Some(0.0));
    assert_eq!(failed.metric_savings, vec![("TBT", 1050.0)]);
    assert_eq!(rows(&failed), 1);
}

#[test]
fn mainthread_work_takes_no_blocking_time_saving_without_the_metric() {
    let heavy = page(|a| {
        a.main_thread_tasks
            .push(task("scriptEvaluation", None, 0.0, 1000.0));
    });
    let result = run("mainthread-work-breakdown", &heavy);
    assert_eq!(result.score, Some(0.5));
    assert!(result.warnings.iter().any(|w| w.contains("not simulated")));
}

#[test]
fn long_tasks_are_not_applicable_when_none_is_long() {
    // 10 ms at 4x is 40 ms: short of the 50 ms of a long task.
    let artifacts = page(|a| {
        a.main_thread_tasks
            .push(task("scriptEvaluation", None, 0.0, 10.0));
    });
    let result = run("long-tasks", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::NotApplicable);
}

#[test]
fn long_tasks_list_a_long_task() {
    let artifacts = page(|a| {
        a.main_thread_tasks.push(task(
            "scriptEvaluation",
            Some("https://example.com/app.js"),
            120.0,
            120.0,
        ));
    });
    let metrics = metrics_with(|m| m.total_blocking_time = Some(metric(300.0)));
    let result = run_with("long-tasks", &artifacts, &metrics, &Settings::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(result.display_value.as_deref(), Some("1 long task found"));
    assert_eq!(rows(&result), 1);
    assert_eq!(result.metric_savings, vec![("TBT", 300.0)]);
}

#[test]
fn main_thread_tasks_list_the_tasks_over_five_ms() {
    let artifacts = page(|a| {
        a.main_thread_tasks.push(task("other", None, 0.0, 3.0));
        a.main_thread_tasks.push(task("other", None, 10.0, 30.0));
    });
    let result = run("main-thread-tasks", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn main_thread_tasks_are_empty_with_no_tasks() {
    let result = run(
        "main-thread-tasks",
        &page(|a| a.gaps.push(Gap::new(facts::MAIN_THREAD, "none"))),
    );
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
    let empty = run("main-thread-tasks", &page(|_| {}));
    assert_eq!(empty.score, Some(1.0));
    assert_eq!(rows(&empty), 0);
}

// --- Page audits ------------------------------------------------------------------------------

fn document(
    url: &str,
    response_ms: Option<f64>,
    start_ms: f64,
) -> crate::lighthouse::artifacts::NetworkRequest {
    let mut doc = request(url, ResourceType::Document, 1000, 1000);
    doc.server_response_ms = response_ms;
    doc.start_ms = start_ms;
    doc
}

#[test]
fn server_response_time_fails_when_the_document_is_slow() {
    let artifacts = page(|a| {
        a.network_requests
            .push(document("https://example.com/", Some(900.0), 0.0))
    });
    let result = run("server-response-time", &artifacts);
    // 900 ms is over 600 ms: the saving is 800 ms, which fails the metricSavings score.
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.numeric_value, Some(900.0));
}

#[test]
fn server_response_time_passes_when_the_document_is_fast() {
    let artifacts = page(|a| {
        a.network_requests
            .push(document("https://example.com/", Some(300.0), 0.0))
    });
    let result = run("server-response-time", &artifacts);
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn server_response_time_errors_without_a_measured_response() {
    let artifacts = page(|a| {
        a.network_requests
            .push(document("https://example.com/", None, 0.0))
    });
    let result = run("server-response-time", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn redirects_fail_when_the_document_redirects() {
    let mut first = document("https://example.com/", Some(100.0), 0.0);
    first.redirect_destination = Some(1);
    let second = document("https://example.com/home", Some(100.0), 300.0);
    let artifacts = page(|a| {
        a.network_requests.push(first);
        a.network_requests.push(second);
    });
    let result = run("redirects", &artifacts);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.numeric_value, Some(300.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn redirects_pass_without_a_redirect() {
    let artifacts = page(|a| {
        a.network_requests
            .push(document("https://example.com/", Some(100.0), 0.0))
    });
    let result = run("redirects", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 0);
}

#[test]
fn bf_cache_fails_with_a_reason_and_passes_without() {
    let failing = page(|a| {
        a.bf_cache_failures.push(BfCacheFailure {
            reason: "UnloadHandlerExistsInMainFrame".to_string(),
            kind: "PageSupportNeeded",
            explanation: "The page registers an unload handler.".to_string(),
        });
    });
    let result = run("bf-cache", &failing);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(result.display_value.as_deref(), Some("1 failure reason"));
    assert_eq!(rows(&result), 1);

    let passing = run("bf-cache", &page(|_| {}));
    assert_eq!(passing.score, Some(1.0));
}

#[test]
fn bf_cache_errors_when_the_failures_were_not_gathered() {
    let artifacts = page(|a| a.gaps.push(Gap::new(facts::BF_UNLOAD, "not collected")));
    let result = run("bf-cache", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Error);
}

#[test]
fn user_timings_list_measures_first_and_leave_out_goog_entries() {
    let artifacts = page(|a| {
        a.user_timings.push(UserTiming {
            name: "app-start".to_string(),
            kind: "mark",
            start_ms: 10.0,
            duration_ms: 0.0,
        });
        a.user_timings.push(UserTiming {
            name: "load".to_string(),
            kind: "measure",
            start_ms: 0.0,
            duration_ms: 50.0,
        });
        a.user_timings.push(UserTiming {
            name: "goog_internal".to_string(),
            kind: "mark",
            start_ms: 1.0,
            duration_ms: 0.0,
        });
    });
    let result = run("user-timings", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 2);
    let first = result
        .details
        .as_ref()
        .map(|d| d["items"][0]["timingType"].clone());
    assert_eq!(
        first
            .and_then(|v| v.as_str().map(str::to_string))
            .as_deref(),
        Some("Measure")
    );
}

#[test]
fn user_timings_are_not_applicable_when_there_are_none() {
    let only_google = page(|a| {
        a.user_timings.push(UserTiming {
            name: "goog_x".to_string(),
            kind: "mark",
            start_ms: 0.0,
            duration_ms: 0.0,
        });
    });
    assert_eq!(
        run("user-timings", &only_google).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

// --- Network audits ---------------------------------------------------------------------------

#[test]
fn network_requests_list_every_request() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            900,
            2000,
        ));
        a.network_requests.push(request(
            "https://example.com/a.js",
            ResourceType::Script,
            400,
            800,
        ));
    });
    let result = run("network-requests", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 2);
}

#[test]
fn network_requests_error_when_the_log_was_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("network-requests", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn network_rtt_adds_the_base_rtt_to_each_origin() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            900,
            2000,
        ));
    });
    let metrics = metrics_with(|m| {
        m.rtt_ms = Some(150.0);
        m.additional_rtt_by_origin = vec![
            ("https://cdn.example".to_string(), 30.0),
            ("__SUMMARY__".to_string(), 999.0),
        ];
    });
    let result = run_with("network-rtt", &artifacts, &metrics, &Settings::default());
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.numeric_value, Some(180.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn network_rtt_is_not_applicable_without_requests_and_errors_without_analysis() {
    assert_eq!(
        run("network-rtt", &page(|_| {})).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            900,
            2000,
        ));
    });
    assert_eq!(
        run("network-rtt", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn network_server_latency_reports_the_slowest_origin() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            900,
            2000,
        ));
    });
    let metrics = metrics_with(|m| {
        m.rtt_ms = Some(150.0);
        m.server_response_time_by_origin = vec![
            ("https://api.example".to_string(), 420.0),
            ("https://cdn.example".to_string(), 80.0),
        ];
    });
    let result = run_with(
        "network-server-latency",
        &artifacts,
        &metrics,
        &Settings::default(),
    );
    assert_eq!(result.score, Some(1.0));
    assert_eq!(result.numeric_value, Some(420.0));
}

#[test]
fn resource_summary_lists_every_type_with_third_party_last() {
    let mut third = request("https://ads.example/x.js", ResourceType::Script, 1000, 1000);
    third.first_party = false;
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            500,
            900,
        ));
        a.network_requests.push(third);
    });
    let result = run("resource-summary", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(result.score, None);
    assert_eq!(rows(&result), 9);
    let last = result
        .details
        .as_ref()
        .map(|d| d["items"][8]["resourceType"].clone());
    assert_eq!(
        last.and_then(|v| v.as_str().map(str::to_string)).as_deref(),
        Some("third-party")
    );
}

#[test]
fn diagnostics_summarises_the_load_and_errors_without_the_analysis() {
    let artifacts = page(|a| {
        a.network_requests.push(request(
            "https://example.com/",
            ResourceType::Document,
            900,
            2000,
        ));
        a.network_requests.push(request(
            "https://example.com/a.js",
            ResourceType::Script,
            400,
            800,
        ));
        a.main_thread_tasks.push(task("other", None, 0.0, 60.0));
    });
    let metrics = metrics_with(|m| {
        m.rtt_ms = Some(150.0);
        m.throughput_kbps = Some(1638.4);
    });
    let result = run_with("diagnostics", &artifacts, &metrics, &Settings::default());
    assert_eq!(result.score, Some(1.0));
    let item = result.details.as_ref().map(|d| d["items"][0].clone());
    assert_eq!(
        item.as_ref().map(|i| i["numRequests"].clone()),
        Some(serde_json::json!(2))
    );
    assert_eq!(
        item.as_ref().map(|i| i["numTasksOver50ms"].clone()),
        Some(serde_json::json!(1))
    );
    assert_eq!(
        item.map(|i| i["mainDocumentTransferSize"].clone()),
        Some(serde_json::json!(900))
    );
    assert_eq!(
        run("diagnostics", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

// --- Visual audits ----------------------------------------------------------------------------

fn shift(score: f64) -> LayoutShift {
    LayoutShift {
        selector: "img".to_string(),
        snippet: "<img>".to_string(),
        score,
        cause: "unsized-image",
        cause_url: None,
    }
}

#[test]
fn layout_shifts_fail_when_cls_is_above_its_p10() {
    let artifacts = page(|a| a.trace_elements.layout_shifts.push(shift(0.2)));
    let metrics = metrics_with(|m| m.cumulative_layout_shift = Some(metric(0.3)));
    let result = run_with("layout-shifts", &artifacts, &metrics, &Settings::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::MetricSavings);
    assert_eq!(result.score, Some(0.0));
    assert_eq!(rows(&result), 1);
}

#[test]
fn layout_shifts_pass_when_cls_is_within_its_p10() {
    let artifacts = page(|a| a.trace_elements.layout_shifts.push(shift(0.02)));
    let metrics = metrics_with(|m| m.cumulative_layout_shift = Some(metric(0.05)));
    let result = run_with("layout-shifts", &artifacts, &metrics, &Settings::default());
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(result.score, Some(1.0));
}

#[test]
fn layout_shifts_are_not_applicable_without_shifts_and_error_without_cls() {
    let none = page(|_| {});
    let metrics = metrics_with(|m| m.cumulative_layout_shift = Some(metric(0.0)));
    assert_eq!(
        run_with("layout-shifts", &none, &metrics, &Settings::default()).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
    let shifted = page(|a| a.trace_elements.layout_shifts.push(shift(0.2)));
    assert_eq!(
        run("layout-shifts", &shifted).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn non_composited_animations_list_an_animation_on_the_main_thread() {
    let artifacts = page(|a| {
        a.trace_elements
            .non_composited_animations
            .push(AnimatedElement {
                selector: "div".to_string(),
                snippet: "<div>".to_string(),
                animation_name: Some("slide".to_string()),
                properties: vec!["top".to_string()],
            });
    });
    let result = run("non-composited-animations", &artifacts);
    assert_eq!(result.score_display_mode, ScoreDisplayMode::Informative);
    assert_eq!(
        result.display_value.as_deref(),
        Some("1 animated element found")
    );
    assert_eq!(rows(&result), 1);
}

#[test]
fn non_composited_animations_are_not_applicable_when_none_or_on_old_chrome() {
    assert_eq!(
        run("non-composited-animations", &page(|_| {})).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
    let old = page(|a| {
        a.host_user_agent = chrome_80();
        a.trace_elements
            .non_composited_animations
            .push(AnimatedElement {
                selector: "div".to_string(),
                snippet: "<div>".to_string(),
                animation_name: None,
                properties: vec!["top".to_string()],
            });
    });
    assert_eq!(
        run("non-composited-animations", &old).score_display_mode,
        ScoreDisplayMode::NotApplicable
    );
}

fn image(src: &str) -> ImageElement {
    ImageElement {
        src: src.to_string(),
        selector: "img".to_string(),
        snippet: "<img>".to_string(),
        displayed_width: 100,
        displayed_height: 50,
        ..ImageElement::default()
    }
}

#[test]
fn unsized_images_fail_on_an_image_with_no_size() {
    let artifacts = page(|a| a.image_elements.push(image("https://example.com/a.png")));
    let result = run("unsized-images", &artifacts);
    assert_eq!(result.score, Some(0.5));
    assert_eq!(rows(&result), 1);
}

#[test]
fn unsized_images_pass_with_attributes_or_css_sizing() {
    let attributes = ImageElement {
        attribute_width: Some("100".to_string()),
        attribute_height: Some("50px".to_string()),
        ..image("https://example.com/a.png")
    };
    let css = ImageElement {
        css_sized: true,
        ..image("https://example.com/b.png")
    };
    let background = ImageElement {
        is_css: true,
        ..image("https://example.com/c.png")
    };
    let svg = image("data:image/svg+xml;utf8,<svg/>");
    let artifacts = page(|a| {
        a.image_elements.push(attributes);
        a.image_elements.push(css);
        a.image_elements.push(background);
        a.image_elements.push(svg);
    });
    let result = run("unsized-images", &artifacts);
    assert_eq!(result.score, Some(1.0));
    assert_eq!(rows(&result), 0);
}

#[test]
fn unsized_images_error_when_images_were_not_gathered() {
    let artifacts = page(|a| a.gaps.push(Gap::new(facts::IMAGE_LAYOUT, "not collected")));
    assert_eq!(
        run("unsized-images", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}

#[test]
fn the_screenshot_audits_error_without_a_screenshot_and_show_one_when_present() {
    for id in ["final-screenshot", "screenshot-thumbnails"] {
        let result = run(id, &page(|_| {}));
        assert_eq!(result.score_display_mode, ScoreDisplayMode::Error, "{id}");
        let shot = page(|a| {
            a.final_screenshot = Some(vec![0x89, b'P', b'N', b'G']);
            a.screenshot_width = 10;
            a.screenshot_height = 20;
        });
        let shown = run(id, &shot);
        assert_eq!(
            shown.score_display_mode,
            ScoreDisplayMode::Informative,
            "{id}"
        );
        assert!(shown.modelled);
        assert!(shown.details.is_some());
        assert!(
            result
                .error_message
                .as_deref()
                .is_some_and(|m| !m.is_empty()),
            "{id} names the missing screenshot"
        );
    }
}

// --- Scripts ----------------------------------------------------------------------------------

#[test]
fn script_treemap_data_has_one_node_per_script() {
    let artifacts = page(|a| {
        a.scripts.push(ScriptArtifact {
            url: "https://example.com/app.js".to_string(),
            resource_size: 1000,
            executed_bytes: Some(400),
            ..ScriptArtifact::default()
        });
    });
    let result = run("script-treemap-data", &artifacts);
    assert_eq!(result.score, Some(1.0));
    let node = result.details.as_ref().map(|d| d["nodes"][0].clone());
    assert_eq!(
        node.as_ref().map(|n| n["unusedBytes"].clone()),
        Some(serde_json::json!(600))
    );
    assert_eq!(
        node.map(|n| n["name"].clone()),
        Some(serde_json::json!("https://example.com/app.js"))
    );
}

#[test]
fn script_treemap_data_errors_when_scripts_were_not_gathered() {
    let artifacts = page(|a| a.error = Some("the page was not gathered".to_string()));
    assert_eq!(
        run("script-treemap-data", &artifacts).score_display_mode,
        ScoreDisplayMode::Error
    );
}
