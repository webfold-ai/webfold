//! Single-operator client for the CLI and stdio MCP. No caller-supplied profile paths.
use super::*;

#[derive(Default)]
pub struct LocalBrowser {
    page: Option<LivePage>,
}

impl LocalBrowser {
    pub async fn execute(&mut self, args: Value) -> Result<Value, String> {
        match timeout(Duration::from_secs(90), self.operation(args)).await {
            Ok(result) => result,
            Err(_) => {
                self.page = None;
                Err("browser operation timed out; target discarded, outcome unknown".into())
            }
        }
    }

    async fn operation(&mut self, args: Value) -> Result<Value, String> {
        let action = args["action"].as_str().ok_or("missing action")?;
        if action == "close" {
            self.page = None;
            return Ok(json!({"closed":true}));
        }
        if action == "open" {
            let url = args["url"].as_str().ok_or("missing url")?;
            self.page = None;
            let profile = std::env::var_os("WEBFOLD_PROFILE_DIR")
                .map(std::path::PathBuf::from)
                .as_deref()
                .map(open_profile)
                .transpose()?;
            self.page = Some(LivePage::open_with_profile(url, false, profile).await?);
        }
        let page = self.page.as_mut().ok_or("open a page first")?;
        match action {
            "open" | "observe" => {}
            "audit" => return page.accessibility().await,
            #[cfg(feature = "secrets")]
            "login" => {
                return page
                    .login_here(
                        args["credential"].as_str().ok_or("missing credential")?,
                        args["code"].as_str(),
                    )
                    .await
            }
            "navigate" => {
                let url = args["url"].as_str().ok_or("missing url")?;
                let parsed = url::Url::parse(url).map_err(|_| "invalid URL")?;
                if !matches!(parsed.scheme(), "https" | "http") || parsed.host_str().is_none() {
                    return Err("expected HTTP(S)".into());
                }
                let response = dispatch(&mut page.session, "Page.navigate", json!({"url":url}))
                    .await
                    .map_err(|(_, m)| m)?;
                if response["errorText"].is_string()
                    || response["responseCode"].as_u64().is_none()
                    || response["isDownload"] == true
                {
                    return Err("navigation did not commit".into());
                }
            }
            _ => {
                let op = serde_json::from_value(args.clone())
                    .map_err(|_| "invalid browser operation")?;
                let result = page.interact(op).await?;
                if !result.is_null() {
                    return Ok(result);
                }
            }
        }
        if matches!(action, "open" | "navigate" | "observe") {
            if let Some(selector) = args["selector"].as_str() {
                page.wait_visible(selector, args["timeout_ms"].as_u64().unwrap_or(5000))
                    .await?;
            }
        }
        let result = page
            .observe(
                if matches!(action, "open" | "navigate") && args["selector"].is_null() {
                    1000
                } else {
                    0
                },
            )
            .await?;
        Ok(
            json!({"url":result.final_url,"status":result.status,"title":result.title,"markdown":result.markdown}),
        )
    }
}
