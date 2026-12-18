use serde_json::{json, Value};
use url::{Host, Url};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LlmTarget {
    Owned(String),
    Ollama { base: String, model: String },
}

pub fn cached_llm_loaded(target: &LlmTarget, cached: Option<&(LlmTarget, bool)>) -> bool {
    cached.is_some_and(|(previous, loaded)| previous == target && *loaded)
}

/// A leased engine still belongs to the loaded model; clearing its ID unloads it.
pub fn asr_unload_enabled(model_id: Option<&str>) -> bool {
    model_id.is_some()
}

/// Native Ollama endpoint, restricted to HTTP(S) on loopback.
pub fn ollama_endpoint(base: &str, action: &str) -> Option<Url> {
    let mut url = Url::parse(base.trim()).ok()?;
    let loopback = match url.host()? {
        Host::Domain(host) => host.eq_ignore_ascii_case("localhost"),
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    };
    if !loopback
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    let root = ["/v1", "/api/chat", "/api/generate", "/api/ps"]
        .iter()
        .find_map(|suffix| path.strip_suffix(suffix))
        .unwrap_or(path);
    let path = format!("{root}/api/{action}");
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Some(url)
}

pub fn unload_body(model: &str) -> Value {
    json!({ "model": model, "keep_alive": 0 })
}

/// Return the server's canonical name, including Ollama's implicit :latest tag.
pub fn loaded_model<'a>(selected: &str, loaded: &'a [String]) -> Option<&'a str> {
    if selected.is_empty() {
        return None;
    }
    let has_tag = selected
        .rsplit('/')
        .next()
        .is_some_and(|name| name.contains(':'));
    loaded
        .iter()
        .find(|name| {
            name.as_str() == selected || (!has_tag && name.as_str() == format!("{selected}:latest"))
        })
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_status_from_another_model_or_endpoint_does_not_enable_unload() {
        let target = LlmTarget::Ollama {
            base: "http://localhost:11434/v1".into(),
            model: "qwen:35b".into(),
        };
        assert!(!cached_llm_loaded(&target, None));
        assert!(cached_llm_loaded(&target, Some(&(target.clone(), true))));
        assert!(!cached_llm_loaded(&target, Some(&(target.clone(), false))));
        for previous in [
            LlmTarget::Ollama {
                base: "http://localhost:22434/v1".into(),
                model: "qwen:35b".into(),
            },
            LlmTarget::Ollama {
                base: "http://localhost:11434/v1".into(),
                model: "other:7b".into(),
            },
            LlmTarget::Owned("qwen:35b".into()),
        ] {
            assert!(!cached_llm_loaded(&target, Some(&(previous, true))));
        }
    }

    #[test]
    fn asr_stays_enabled_while_the_engine_is_borrowed_and_disables_on_unload() {
        assert!(!asr_unload_enabled(None)); // startup / load not completed
        assert!(asr_unload_enabled(Some("nemotron-3.5")));
        // Taking the engine for batch/streaming does not clear the loaded ID.
        assert!(asr_unload_enabled(Some("nemotron-3.5")));
        assert!(!asr_unload_enabled(None)); // explicit unload invalidates a lease
    }

    #[test]
    fn native_urls_keep_the_configured_port_and_support_ipv6() {
        for (base, expected) in [
            (
                "http://localhost:11434/v1/",
                "http://localhost:11434/api/generate",
            ),
            (
                "http://127.0.0.2:22434",
                "http://127.0.0.2:22434/api/generate",
            ),
            (
                "http://[::1]:11434/api/chat",
                "http://[::1]:11434/api/generate",
            ),
            (
                "https://localhost:443/prefix/v1",
                "https://localhost/prefix/api/generate",
            ),
        ] {
            assert_eq!(
                ollama_endpoint(base, "generate").unwrap().as_str(),
                expected
            );
        }
        assert_eq!(
            ollama_endpoint("http://localhost:11434/v1", "ps")
                .unwrap()
                .path(),
            "/api/ps"
        );
    }

    #[test]
    fn remote_and_misleading_addresses_never_receive_an_unload_request() {
        for base in [
            "https://localhost.example.com/v1",
            "https://example.com/127.0.0.1/v1",
            "http://192.168.1.2:11434/v1",
            "http://localhost@evil.example/v1",
            "ftp://127.0.0.1/v1",
            "cli://localhost",
            "invalid",
        ] {
            assert!(ollama_endpoint(base, "generate").is_none(), "{base}");
        }
    }

    #[test]
    fn unload_sends_only_the_selected_model_and_numeric_zero() {
        assert_eq!(
            unload_body("qwen4-cloudroom:35b-a3b-4bit"),
            json!({
                "model": "qwen4-cloudroom:35b-a3b-4bit", "keep_alive": 0
            })
        );
    }

    #[test]
    fn only_a_loaded_active_model_enables_unload() {
        let models = vec!["other:7b".into(), "qwen:latest".into()];
        assert_eq!(loaded_model("qwen", &models), Some("qwen:latest"));
        assert_eq!(loaded_model("qwen:latest", &models), Some("qwen:latest"));
        assert_eq!(loaded_model("qwen:35b", &models), None);
        assert_eq!(loaded_model("", &models), None);
        assert_eq!(loaded_model("qwen", &[]), None);
        assert_eq!(
            loaded_model(
                "localhost:5000/org/qwen",
                &["localhost:5000/org/qwen:latest".into()]
            ),
            Some("localhost:5000/org/qwen:latest")
        );
    }
}
