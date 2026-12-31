use super::*;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Options {
    pub max_output_tokens: Option<usize>,
    pub output_parameter: String,
    pub supports_usage: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub disable_thinking: bool,
    pub execution_location: String,
    pub pricing: Option<Price>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Price {
    pub currency: String,
    pub input_micros: u64,
    pub output_micros: u64,
}
pub(crate) fn validate(v: &Value) -> Res<Options> {
    let Some(study) = v.get("material_study") else {
        return Ok(Options::default());
    };
    let opts: Options =
        serde_json::from_value(study.clone()).map_err(|_| "资料模型能力配置无效")?;
    if !matches!(
        opts.output_parameter.as_str(),
        "" | "max_tokens" | "max_completion_tokens"
    ) || !matches!(opts.execution_location.as_str(), "" | "local" | "remote")
        || opts
            .max_output_tokens
            .is_some_and(|i| i == 0 || i > 16_777_216)
        || v.get("context_window")
            .is_some_and(|n| !matches!(n.as_u64(), Some(1..=16_777_216)))
        || opts.pricing.as_ref().is_some_and(|p| {
            !matches!(p.currency.as_str(), "CNY" | "USD")
                || p.input_micros > 1_000_000_000_000
                || p.output_micros > 1_000_000_000_000
        })
    {
        return Err("请检查上下文、输出上限和计价参数".into());
    }
    Ok(opts)
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Capacity {
    pub window: usize,
    pub configured: Option<usize>,
    pub observed: Option<usize>,
    pub options: Options,
    pub local: bool,
}

type Cache = HashMap<(String, String, String), (Instant, usize)>;
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

pub fn loopback(url: &str) -> bool {
    url.parse::<ureq::http::Uri>().is_ok_and(|u| {
        matches!(u.scheme_str(), Some("http" | "https"))
            && matches!(u.host(), Some("localhost" | "127.0.0.1" | "[::1]"))
            && !url.contains(['@', '?', '#'])
    })
}
pub fn resolve(c: &Connection, id: &str) -> Res<Capacity> {
    let provider = crate::rag::providers::get_provider_row(c, id)?.ok_or("提供方已移除")?;
    let options = validate(&provider.capabilities)?;
    let destination = provider.base_url.trim();
    let local = provider.kind == "ollama"
        && (destination.is_empty() || loopback(destination))
        && !provider.model.to_ascii_lowercase().contains("cloud")
        && options.execution_location == "local";
    let configured = provider
        .capabilities
        .get("context_window")
        .and_then(Value::as_u64)
        .filter(|v| *v > 0 && *v <= 16_777_216)
        .map(|v| v as usize);
    let key = (provider.id, provider.base_url, provider.model);
    let observed = CACHE
        .lock()
        .map_err(err)?
        .get(&key)
        .filter(|(t, _)| t.elapsed() < Duration::from_secs(300))
        .map(|(_, n)| *n);
    Ok(Capacity {
        window: configured.into_iter().chain(observed).min().unwrap_or(8192),
        configured,
        observed,
        options,
        local,
    })
}
fn detect(body: &str, model: &str) -> Res<usize> {
    let data: Value = serde_json::from_str(body).map_err(|_| "无法解析本机模型信息")?;
    let mut matches = data["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["name"].as_str() == Some(model) || m["model"].as_str() == Some(model));
    let found = matches.next().and_then(|m| m["context_length"].as_u64());
    match found {
        Some(n @ 1..=16_777_216) if matches.next().is_none() => Ok(n as usize),
        _ => Err("模型未加载或未报告唯一的上下文容量，请手动设置".into()),
    }
}

#[tauri::command]
pub async fn inspect_study_model(app: AppHandle, provider_id: String) -> Res<Capacity> {
    tauri::async_runtime::spawn_blocking(move || {
        let c = db::get_connection(&app)?;
        let p = crate::rag::providers::get_provider_row(&c, &provider_id)?.ok_or("提供方不存在")?;
        if !resolve(&c, &provider_id)?.local {
            return Err("只能检测已确认在本机运行的 Ollama".into());
        }
        let base = p
            .base_url
            .trim()
            .trim_end_matches('/')
            .trim_end_matches("/v1");
        let url = format!(
            "{}/api/ps",
            if base.is_empty() {
                "http://127.0.0.1:11434"
            } else {
                base
            }
        );
        let key = (provider_id.clone(), p.base_url, p.model);
        CACHE.lock().map_err(err)?.remove(&key);
        let size = read_running_window(&url, &key.2)?;
        CACHE
            .lock()
            .map_err(err)?
            .insert(key, (Instant::now(), size));
        resolve(&c, &provider_id)
    })
    .await
    .map_err(err)?
}
fn read_running_window(url: &str, model: &str) -> Res<usize> {
    let mut response = crate::assistant::transport::build_chat_agent(3000, true)
        .get(url)
        .call()
        .map_err(|_| "无法读取本机 Ollama 的运行信息")?;
    if !response.status().is_success() {
        return Err("本机服务未提供运行信息".into());
    }
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(1_048_576)
        .read_to_string(&mut body)
        .map_err(|_| "读取容量失败")?;
    detect(&body, model)
}
pub fn estimate(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    text.chars().count() - ascii + ascii.div_ceil(3)
}
pub fn count(messages: &[PromptMessage]) -> Res<usize> {
    Ok(estimate(&serde_json::to_string(messages).map_err(err)?))
}
impl Capacity {
    pub fn reserve(&self, final_step: bool) -> usize {
        (if final_step {
            2048.min(self.window / 4)
        } else {
            (self.window / 8).clamp(256, 1024)
        })
        .min(self.options.max_output_tokens.unwrap_or(usize::MAX))
    }
    pub fn input(&self, final_step: bool) -> usize {
        self.window
            .saturating_sub(self.reserve(final_step) + 256.max(self.window.div_ceil(8)))
    }
    pub fn apply(&self, req: &mut ChatTransportRequest, final_step: bool) -> Res<()> {
        if count(&req.messages)? > self.input(final_step) {
            return Err("消息超出模型容量，请重新分批".into());
        }
        let limit = self.reserve(final_step);
        req.output_limit = match self.options.output_parameter.as_str() {
            "max_tokens" => Some(("max_tokens", limit)),
            "max_completion_tokens" => Some(("max_completion_tokens", limit)),
            _ => None,
        };
        req.include_usage = self.options.supports_usage;
        if self.options.disable_thinking {
            if !matches!(
                req.url.as_str(),
                "https://api.deepseek.com/chat/completions"
                    | "https://api.deepseek.com/v1/chat/completions"
            ) {
                return Err("仅 DeepSeek 官方端点支持此资料学习设置，请重新核对模型配置".into());
            }
            req.disable_thinking = true;
        }
        Ok(())
    }
}
impl Price {
    pub fn micros(&self, input: usize, output: usize) -> u64 {
        ((input as u128 * self.input_micros as u128 + output as u128 * self.output_micros as u128)
            .div_ceil(1_000_000))
        .min(u64::MAX as u128) as u64
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn estimated_budget_and_price() {
        let mut cap = Capacity {
            window: 8192,
            configured: None,
            observed: None,
            options: Options::default(),
            local: false,
        };
        assert_eq!(cap.input(true), 5120);
        cap.window = 32768;
        assert_eq!(cap.input(true), 26624);
        assert_eq!(estimate("ABCD图😀"), 4);
        assert_eq!(
            Price {
                currency: "CNY".into(),
                input_micros: 2_000_000,
                output_micros: 8_000_000
            }
            .micros(100000, 10000),
            280000
        );
    }
    #[test]
    fn ollama_capacity_only_reads_ps_and_uses_lower_window() {
        use crate::test_support::*;
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", socket.local_addr().unwrap());
        let url = format!("{base}/api/ps");
        let handle = std::thread::spawn(move || {
            let (mut io, _) = socket.accept().unwrap();
            let mut data = [0; 2048];
            let n = io.read(&mut data).unwrap();
            assert!(String::from_utf8_lossy(&data[..n]).starts_with("GET /api/ps "));
            let body = r#"{"models":[{"name":"unique-fixture","context_length":16384}]}"#;
            write!(
                io,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let n = read_running_window(&url, "unique-fixture").unwrap();
        handle.join().unwrap();
        assert_eq!(n, 16384);
        assert!(read_running_window(&url, "unique-fixture").is_err());
        let f = open_fixture_db();
        let c = f.open_connection().unwrap();
        insert_fixture_ollama_provider(&c).unwrap();
        let id = FIXTURE_OLLAMA_PROVIDER;
        let key = (id.to_string(), base.clone(), "unique-fixture".to_string());
        CACHE
            .lock()
            .unwrap()
            .insert(key.clone(), (Instant::now(), n));
        for (configured, want) in [(32768, 16384), (4096, 4096)] {
            c.execute("UPDATE inference_providers SET model='unique-fixture',base_url=?1,capabilities=json_object('context_window',?2,'material_study',json_object('execution_location','local')) WHERE id=?3",params![base,configured,id]).unwrap();
            let cap = resolve(&c, id).unwrap();
            assert!(cap.local);
            assert_eq!(cap.window, want);
        }
        c.execute(
            "UPDATE inference_providers SET model='unique-fixture:cloud' WHERE id=?1",
            [id],
        )
        .unwrap();
        let cap = resolve(&c, id).unwrap();
        assert!(!cap.local);
        assert_eq!(cap.observed, None);
        CACHE.lock().unwrap().remove(&key);
        assert!(detect(r#"{"models":[]}"#, "m").is_err());
        assert!(detect(r#"{"models":[{"name":"m","context_length":4096},{"name":"m","context_length":8192}]}"#,"m").is_err());
    }
    #[test]
    fn detect_only_loaded_exact_models() {
        let data = r#"{"models":[{"name":"m:1","context_length":32768}]}"#;
        assert_eq!(detect(data, "m:1").unwrap(), 32768);
        assert!(detect(data, "m").is_err());
        assert!(loopback("http://127.0.0.1:11434/v1"));
        assert!(!loopback("http://example.org"));
        assert!(validate(&serde_json::json!({"material_study":{},"context_window":-5})).is_err());
    }
}
