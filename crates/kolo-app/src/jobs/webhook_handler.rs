//! Outbound webhook job handler.

use kolo_core::KoloError;
use kolo_jobs::{Job, JobHandler, JobKind};
use serde_json::Value;

pub struct WebhookJobHandler;

#[async_trait::async_trait]
impl JobHandler for WebhookJobHandler {
    fn kind(&self) -> JobKind {
        JobKind::OutboundWebhook
    }

    async fn handle(&self, job: Job) -> Result<(), KoloError> {
        let url = job
            .payload
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| KoloError::Validation("webhook payload missing url".to_owned()))?;
        let body = job.payload.get("body").cloned().unwrap_or(Value::Null);
        let response = send(url, &body).await?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(KoloError::Store(format!(
            "webhook {url} returned HTTP {}",
            response.status()
        )))
    }
}

async fn send(url: &str, body: &Value) -> Result<reqwest::Response, KoloError> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|error| KoloError::Config(format!("webhook client: {error}")))?
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|error| KoloError::Store(format!("webhook send: {error}")))
}
