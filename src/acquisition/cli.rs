//! CLI adapter for the library's finite tiered acquisition path.

pub fn scrape(url: &str, args: &[String]) -> Result<String, String> {
    fn number(args: &[String], flag: &str, default: u32) -> Result<u32, String> {
        let Some(index) = args.iter().position(|arg| arg == flag) else {
            return Ok(default);
        };
        args.get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?
            .parse()
            .map_err(|_| format!("invalid value for {flag}"))
    }
    let budget = number(args, "--action-budget", 3)?;
    let timeout = number(args, "--timeout", 20)?;
    if timeout == 0 {
        return Err("acquisition timeout must be positive".into());
    }
    let rendered = args.iter().any(|arg| arg == "--render");
    let json = args.iter().any(|arg| arg == "--recovery-json");
    let mut browser_options = webfold::acquisition::browser::BrowserOptions {
        deadline: std::time::Duration::from_secs(u64::from(timeout)),
        ..Default::default()
    };
    for (index, arg) in args.iter().enumerate() {
        if matches!(
            arg.as_str(),
            "--wait-for"
                | "--wait-selector"
                | "--browser"
                | "--expand-disclosures"
                | "--document-selector"
        ) {
            if !rendered {
                return Err(format!("{arg} requires --render"));
            }
            let value = args
                .get(index + 1)
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("missing value for {arg}"))?;
            match arg.as_str() {
                "--wait-for" => browser_options.ready_texts.push(value.clone()),
                "--wait-selector" => browser_options.ready_selector = Some(value.clone()),
                "--browser" => browser_options.endpoint = Some(value.clone()),
                "--expand-disclosures" => browser_options.disclosure_selector = Some(value.clone()),
                "--document-selector" => browser_options.document_selector = Some(value.clone()),
                _ => unreachable!(),
            }
        }
    }
    if json
        && args
            .iter()
            .any(|arg| matches!(arg.as_str(), "--chunk" | "--jsonl"))
    {
        return Err("--recovery-json cannot be combined with --chunk or --jsonl".into());
    }
    browser_options.scroll_document = args.iter().any(|arg| arg == "--scroll-document");
    if browser_options.scroll_document && !rendered {
        return Err("--scroll-document requires --render".into());
    }
    browser_options.include_link_labels = args.iter().any(|arg| arg == "--include-link-labels");
    if browser_options.include_link_labels && !rendered {
        return Err("--include-link-labels requires --render".into());
    }
    browser_options.screenshot = args.iter().any(|arg| arg == "--screenshot");
    let mut requested_options = webfold::html_extract::ExtractionOptions::default();
    if args.iter().any(|arg| arg == "--include-aria-hidden") {
        requested_options.aria_hidden = webfold::html_extract::AriaHiddenPolicy::IncludeSubtree;
    }
    if args.iter().any(|arg| arg == "--include-form-text") {
        requested_options.form_content =
            webfold::html_extract::FormContentPolicy::IncludeNonControlText;
    }
    // Route the explicit extraction policy through the coordinator. The rendered
    // route converts the captured documents under these options; the tiered route
    // converts with the built-in defaults, so a non-default request is refused by
    // name there instead of being silently dropped.
    let policy_route = if rendered {
        webfold::acquisition::coordinator::PolicyRoute::Rendered
    } else {
        webfold::acquisition::coordinator::PolicyRoute::Tiered
    };
    let extraction_options =
        match webfold::acquisition::coordinator::select_policy(policy_route, &requested_options) {
            webfold::acquisition::coordinator::PolicyOutcome::Carried { options, .. } => options,
            webfold::acquisition::coordinator::PolicyOutcome::Refused { refusal, .. } => {
                return Err(format!(
                    "explicit extraction policy refused: {}; --include-aria-hidden and \
                     --include-form-text are carried only by --render",
                    refusal.name()
                ));
            }
        };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    let engine = webfold::Webfold::new(std::sync::Arc::new(
        webfold::fetch::native::NativeFetcher::new(),
    ));
    runtime.block_on(async {
        if rendered {
            let result = tokio::time::timeout(
                std::time::Duration::from_secs(u64::from(timeout)),
                engine.scrape_rendered_with_budget(
                    url,
                    budget,
                    &browser_options,
                    &extraction_options,
                ),
            )
            .await
            .map_err(|_| "acquisition deadline exhausted".to_string())??;
            return if json {
                serde_json::to_string(&result).map_err(|error| error.to_string())
            } else if result.snapshot.state == webfold::acquisition::browser::BrowserState::Rendered
                && !result.markdown.trim().is_empty()
            {
                Ok(result.markdown)
            } else {
                Err(format!(
                    "rendered acquisition {:?}: {}",
                    result.snapshot.state,
                    result.snapshot.blockers.join("; ")
                ))
            };
        }
        if json {
            let trace = tokio::time::timeout(
                std::time::Duration::from_secs(u64::from(timeout)),
                engine.scrape_tiered_trace_with_budget(url, budget),
            )
            .await
            .map_err(|_| "acquisition deadline exhausted".to_string())??;
            return serde_json::to_string(&trace).map_err(|error| error.to_string());
        }
        tokio::time::timeout(
            std::time::Duration::from_secs(u64::from(timeout)),
            engine.scrape_tiered_with_budget(url, budget),
        )
        .await
        .map_err(|_| "acquisition deadline exhausted".to_string())?
    })
}
