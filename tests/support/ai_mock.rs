//! Fake AI provider for the tests: it speaks the Anthropic format (`/v1/messages`) and the
//! OpenAI one (`/chat/completions`), always *streaming* (SSE), and responds with whatever a
//! handler decides based on the request. It records every request so they can be checked.
//!
//! Usage: `mod support; use support::ai_mock::{AiMock, Reply};`

#![allow(dead_code)]

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Fake model response.
#[derive(Clone, Debug)]
pub enum Reply {
    Text(String),
    /// Asks for tools: (id, name, input), with optional text before.
    Tools(Option<String>, Vec<(String, String, Value)>),
    /// Refusal (`stop_reason: refusal` / `content_filter`).
    Refusal,
    /// HTTP error with a message.
    Error(u16, String),
}

impl Reply {
    pub fn text(s: impl Into<String>) -> Self {
        Reply::Text(s.into())
    }
    pub fn json(v: Value) -> Self {
        Reply::Text(v.to_string())
    }
    pub fn tool(name: &str, input: Value) -> Self {
        Reply::Tools(None, vec![(format!("toolu_{}", rand_id()), name.to_string(), input)])
    }
}

fn rand_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(1);
    format!("{:06}", N.fetch_add(1, Ordering::Relaxed))
}

type Handler = Arc<dyn Fn(&Value) -> Reply + Send + Sync>;

#[derive(Clone)]
struct MockState {
    handler: Arc<Mutex<Handler>>,
    requests: Arc<Mutex<Vec<(String, HeaderMap, Value)>>>,
}

pub struct AiMock {
    /// Base URL, e.g. `http://127.0.0.1:1234` (for Anthropic) — for OpenAI use [`AiMock::openai_base`].
    pub url: String,
    st: MockState,
}

impl AiMock {
    pub async fn start() -> AiMock {
        let st = MockState { handler: Arc::new(Mutex::new(Arc::new(|_: &Value| Reply::text("OK")) as Handler)), requests: Arc::default() };
        let app = Router::new()
            .route("/v1/messages", post(anthropic))
            .route("/v1/models", get(models))
            .route("/v1/chat/completions", post(openai))
            .route("/v1/openai/models", get(models))
            .route("/api/tags", get(ollama_tags))
            .with_state(st.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        AiMock { url, st }
    }

    /// Base for OpenAI-compatible providers (`{url}/v1`).
    pub fn openai_base(&self) -> String {
        format!("{}/v1", self.url)
    }

    /// Decides the response based on the request (JSON body exactly as RustMail sent it).
    pub fn on(&self, f: impl Fn(&Value) -> Reply + Send + Sync + 'static) {
        *self.st.handler.lock().unwrap() = Arc::new(f);
    }

    /// Always responds the same.
    pub fn always(&self, r: Reply) {
        self.on(move |_| r.clone());
    }

    /// Responses in order (the last one repeats).
    pub fn sequence(&self, replies: Vec<Reply>) {
        let q = Arc::new(Mutex::new(replies));
        self.on(move |_| {
            let mut q = q.lock().unwrap();
            if q.len() > 1 { q.remove(0) } else { q[0].clone() }
        });
    }

    /// Received requests: (path, headers, body).
    pub fn requests(&self) -> Vec<(String, HeaderMap, Value)> {
        self.st.requests.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.st.requests.lock().unwrap().clear();
    }

    /// All the text sent to the model in the last request (system + messages), to search through.
    pub fn last_prompt(&self) -> String {
        self.requests().last().map(|(_, _, b)| b.to_string()).unwrap_or_default()
    }
}

async fn models(State(st): State<MockState>, headers: HeaderMap) -> Json<Value> {
    st.requests.lock().unwrap().push(("/v1/models".into(), headers, Value::Null));
    Json(json!({"data": [{"id": "modelo-a"}, {"id": "modelo-b"}]}))
}

/// Native Ollama API.
async fn ollama_tags(State(st): State<MockState>, headers: HeaderMap) -> Json<Value> {
    st.requests.lock().unwrap().push(("/api/tags".into(), headers, Value::Null));
    Json(json!({"models": [{"name": "llama3.3:latest", "model": "llama3.3:latest"}, {"name": "qwen3:8b", "model": "qwen3:8b"}]}))
}

fn sse(events: Vec<String>) -> Response {
    Response::builder().header("content-type", "text/event-stream").body(Body::from(events.join(""))).unwrap()
}

fn error(code: u16, msg: &str) -> Response {
    Response::builder()
        .status(StatusCode::from_u16(code).unwrap())
        .header("content-type", "application/json")
        .body(Body::from(json!({"error": {"message": msg}}).to_string()))
        .unwrap()
}

async fn anthropic(State(st): State<MockState>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    st.requests.lock().unwrap().push(("/v1/messages".into(), headers, body.clone()));
    let reply = (st.handler.lock().unwrap().clone())(&body);
    let ev = |name: &str, data: Value| format!("event: {name}\ndata: {data}\n\n");
    let model = body["model"].as_str().unwrap_or("modelo").to_string();
    let mut out = vec![ev(
        "message_start",
        json!({"type": "message_start", "message": {"id": "msg_1", "model": model, "usage": {"input_tokens": 100, "output_tokens": 1}}}),
    )];
    let mut i = 0;
    let stop;
    match reply {
        Reply::Error(code, msg) => return error(code, &msg),
        Reply::Refusal => stop = "refusal",
        Reply::Text(t) => {
            out.push(ev(
                "content_block_start",
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            ));
            // In two chunks, to test streaming.
            let mid = t.char_indices().nth(t.chars().count() / 2).map(|(b, _)| b).unwrap_or(0);
            for part in [&t[..mid], &t[mid..]] {
                out.push(ev(
                    "content_block_delta",
                    json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": part}}),
                ));
            }
            out.push(ev("content_block_stop", json!({"type": "content_block_stop", "index": 0})));
            stop = "end_turn";
        }
        Reply::Tools(text, calls) => {
            if let Some(t) = text {
                out.push(ev(
                    "content_block_start",
                    json!({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}}),
                ));
                out.push(ev(
                    "content_block_delta",
                    json!({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": t}}),
                ));
                out.push(ev("content_block_stop", json!({"type": "content_block_stop", "index": i})));
                i += 1;
            }
            for (id, name, input) in calls {
                out.push(ev("content_block_start", json!({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}})));
                let s = input.to_string();
                let mid = s.len() / 2;
                for part in [&s[..mid], &s[mid..]] {
                    out.push(ev(
                        "content_block_delta",
                        json!({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": part}}),
                    ));
                }
                out.push(ev("content_block_stop", json!({"type": "content_block_stop", "index": i})));
                i += 1;
            }
            stop = "tool_use";
        }
    }
    out.push(ev("message_delta", json!({"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 20}})));
    out.push(ev("message_stop", json!({"type": "message_stop"})));
    sse(out)
}

async fn openai(State(st): State<MockState>, headers: HeaderMap, Json(body): Json<Value>) -> Response {
    st.requests.lock().unwrap().push(("/v1/chat/completions".into(), headers, body.clone()));
    let reply = (st.handler.lock().unwrap().clone())(&body);
    let model = body["model"].as_str().unwrap_or("modelo").to_string();
    let data = |v: Value| format!("data: {v}\n\n");
    let chunk =
        |delta: Value, finish: Value| data(json!({"model": model, "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}));
    let mut out = Vec::new();
    match reply {
        Reply::Error(code, msg) => return error(code, &msg),
        Reply::Refusal => out.push(chunk(json!({}), json!("content_filter"))),
        Reply::Text(t) => {
            let mid = t.char_indices().nth(t.chars().count() / 2).map(|(b, _)| b).unwrap_or(0);
            out.push(chunk(json!({"role": "assistant", "content": &t[..mid]}), Value::Null));
            out.push(chunk(json!({"content": &t[mid..]}), Value::Null));
            out.push(chunk(json!({}), json!("stop")));
        }
        Reply::Tools(text, calls) => {
            if let Some(t) = text {
                out.push(chunk(json!({"role": "assistant", "content": t}), Value::Null));
            }
            for (i, (id, name, input)) in calls.into_iter().enumerate() {
                out.push(chunk(
                    json!({"tool_calls": [{"index": i, "id": id, "type": "function", "function": {"name": name, "arguments": ""}}]}),
                    Value::Null,
                ));
                out.push(chunk(json!({"tool_calls": [{"index": i, "function": {"arguments": input.to_string()}}]}), Value::Null));
            }
            out.push(chunk(json!({}), json!("tool_calls")));
        }
    }
    out.push(data(json!({"model": model, "choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 20}})));
    out.push("data: [DONE]\n\n".into());
    sse(out)
}
