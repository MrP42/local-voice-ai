//! Local Ollama status and bounded cleanup; no prompts or user text are sent.
use super::logic::{ollama_endpoint, unload_body};
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_millis(650);
const EXIT_TIMEOUT: Duration = Duration::from_millis(1900);

// Keep endpoint AND model when the user changes connections or models.
static USED_OLLAMA: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());

fn client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .build()
}

/// Called when dispatching a request (including warm-up), before awaiting the response.
/// A cancelled request can already have loaded the model at the server.
pub fn remember_ollama(base: &str, model: &str) {
    record_model(
        &mut USED_OLLAMA.lock().unwrap_or_else(|e| e.into_inner()),
        base,
        model,
    );
}

fn record_model(used: &mut BTreeSet<(String, String)>, base: &str, model: &str) {
    if model.trim().is_empty() {
        return;
    }
    if let Some(endpoint) = ollama_endpoint(base, "generate") {
        used.insert((endpoint.to_string(), model.to_string()));
    }
}

pub(super) async fn running_models(base: &str) -> Vec<String> {
    let Some(url) = ollama_endpoint(base, "ps") else {
        return Vec::new();
    };
    let result = async {
        let response = client().ok()?.get(url).send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        response.json::<serde_json::Value>().await.ok()
    }
    .await;
    match result {
        Some(value) => value
            .get("models")
            .and_then(|v| v.as_array())
            .map(|models| {
                models
                    .iter()
                    .filter_map(|m| {
                        m.get("name")
                            .or_else(|| m.get("model"))
                            .and_then(|v| v.as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        None => {
            log::debug!("Ollama model status unavailable");
            Vec::new()
        }
    }
}

pub(super) async fn unload_ollama(base: &str, model: &str) {
    let Some(url) = ollama_endpoint(base, "generate") else {
        return;
    };
    let result = async {
        client()?
            .post(url)
            .json(&unload_body(model))
            .send()
            .await?
            .error_for_status()
    }
    .await;
    if !result.is_ok_and(|response| response.status().is_success()) {
        log::warn!("Ollama model unload failed or timed out");
    }
}

/// Run on the exit thread. A detached HTTP worker gets a single shared time budget,
/// independent of the number of models. Existing owned-process cleanup follows this call.
pub fn unload_ollama_on_exit() {
    let used = USED_OLLAMA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    unload_used(used);
}

fn unload_used(used: BTreeSet<(String, String)>) {
    if used.is_empty() {
        return;
    }
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            runtime.block_on(async {
                let requests = used.into_iter().map(|(base, model)| async move {
                    unload_ollama(&base, &model).await;
                });
                let _ =
                    tokio::time::timeout(EXIT_TIMEOUT, futures_util::future::join_all(requests))
                        .await;
            });
        }
        let _ = done_tx.send(());
    });
    if done_rx.recv_timeout(EXIT_TIMEOUT).is_err() {
        log::warn!("Ollama exit cleanup exceeded its time budget");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_lifecycle::logic::loaded_model;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn tracking_keeps_previous_models_and_connections_and_ignores_remote_hosts() {
        let mut used = BTreeSet::new();
        record_model(&mut used, "http://localhost:11434/v1", "first:7b");
        record_model(&mut used, "http://localhost:11434/api/chat", "first:7b");
        record_model(&mut used, "http://127.0.0.1:22434/v1", "second:35b");
        record_model(&mut used, "https://example.com/localhost", "remote");
        record_model(&mut used, "http://localhost:11434", "");
        assert_eq!(
            used.into_iter().collect::<Vec<_>>(),
            vec![
                (
                    "http://127.0.0.1:22434/api/generate".into(),
                    "second:35b".into()
                ),
                (
                    "http://localhost:11434/api/generate".into(),
                    "first:7b".into()
                ),
            ]
        );
    }

    async fn mock(
        status: &'static str,
        body: &'static str,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            loop {
                let mut chunk = [0; 1024];
                let n = socket.read(&mut chunk).await.unwrap();
                assert_ne!(n, 0);
                request.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&request);
                if let Some((headers, body)) = text.split_once("\r\n\r\n") {
                    let length = headers
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break;
                    }
                }
            }
            tokio::time::sleep(delay).await;
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.write_all(response.as_bytes()).await;
            String::from_utf8(request).unwrap()
        });
        (url, task)
    }

    #[tokio::test]
    async fn status_queries_the_native_endpoint_and_enables_only_the_active_model() {
        let (base, request) = mock(
            "200 OK",
            r#"{"models":[{"name":"qwen:latest"},{"model":"other:7b"}]}"#,
            Duration::ZERO,
        )
        .await;
        let models = running_models(&base).await;
        assert_eq!(models, ["qwen:latest", "other:7b"]);
        assert!(loaded_model("qwen", &models).is_some());
        assert!(loaded_model("missing", &models).is_none());
        assert!(request
            .await
            .unwrap()
            .starts_with("GET /api/ps HTTP/1.1\r\n"));
    }

    #[tokio::test]
    async fn unload_posts_the_selected_model_with_zero_keep_alive_and_no_prompt() {
        let (base, request) = mock("200 OK", "{}", Duration::ZERO).await;
        unload_ollama(&base, "qwen:35b").await;
        let request = request.await.unwrap();
        assert!(request.starts_with("POST /api/generate HTTP/1.1\r\n"));
        let body: serde_json::Value =
            serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"model": "qwen:35b", "keep_alive": 0})
        );
    }

    #[tokio::test]
    async fn failed_invalid_and_redirected_status_responses_disable_unload() {
        for (status, body) in [
            ("500 Internal Server Error", "{}"),
            ("200 OK", "invalid"),
            (
                "302 Found\r\nLocation: http://example.invalid/",
                r#"{"models":[{"name":"qwen:latest"}]}"#,
            ),
        ] {
            let (base, request) = mock(status, body, Duration::ZERO).await;
            assert!(running_models(&base).await.is_empty());
            request.await.unwrap();
        }
    }

    #[tokio::test]
    async fn status_has_a_short_timeout() {
        let (base, request) = mock("200 OK", "{}", Duration::from_secs(5)).await;
        let start = std::time::Instant::now();
        assert!(running_models(&base).await.is_empty());
        assert!(start.elapsed() < Duration::from_millis(1500));
        request.abort();
    }

    #[test]
    fn shutdown_sends_an_unload_request_for_each_used_endpoint_and_model() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let ((first, first_request), (second, second_request)) = runtime.block_on(async {
            (
                mock("200 OK", "{}", Duration::ZERO).await,
                mock("200 OK", "{}", Duration::ZERO).await,
            )
        });
        unload_used(BTreeSet::from([
            (first, "first:7b".into()),
            (second, "second:35b".into()),
        ]));
        runtime.block_on(async {
            for (request, model) in [(first_request, "first:7b"), (second_request, "second:35b")] {
                let request = tokio::time::timeout(Duration::from_secs(1), request)
                    .await
                    .unwrap()
                    .unwrap();
                assert!(request.starts_with("POST /api/generate HTTP/1.1\r\n"));
                let body: serde_json::Value =
                    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
                assert_eq!(body, serde_json::json!({"model": model, "keep_alive": 0}));
            }
        });
    }

    #[test]
    fn shutdown_sends_all_recorded_models_in_parallel_with_one_budget() {
        // A separate runtime keeps the mock responsive while the exit caller blocks.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let (used, requests) = runtime.block_on(async {
            let mut used = BTreeSet::new();
            let mut requests = Vec::new();
            for model in ["first:7b", "second:35b", "third:latest", "fourth:7b"] {
                let (base, request) = mock("200 OK", "{}", Duration::from_secs(5)).await;
                used.insert((base, model.to_string()));
                requests.push(request);
            }
            (used, requests)
        });
        let start = std::time::Instant::now();
        unload_used(used);
        assert!(start.elapsed() < Duration::from_secs(2));
        for request in requests {
            request.abort();
        }
    }
}
