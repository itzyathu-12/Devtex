use crate::{credentials, settings};
use reqwest::{
    header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER},
    Client, StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::Path, str::FromStr, time::{Duration, Instant}};
use zeroize::Zeroizing;

const MAX_MESSAGES: usize = 20;
const MAX_MESSAGE_LENGTH: usize = 8_000;
const MAX_CONVERSATION_LENGTH: usize = 50_000;
const MAX_RESPONSE_BYTES: u64 = 2_000_000;
const MAX_RESPONSE_LENGTH: usize = 8_000;
const MAX_ATTEMPTS: usize = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(45);
const CHAT_DEADLINE: Duration = Duration::from_secs(95);
const TEST_DEADLINE: Duration = Duration::from_secs(190);

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    pub mode: Option<String>,
    pub project_path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiResult {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retryable: Option<bool>,
    pub attempts: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_status: Option<u16>,
}

struct ApiFailure {
    category: &'static str,
    message: String,
    retryable: bool,
    http_status: Option<u16>,
    retry_after: Option<Duration>,
}

impl AiResult {
    fn success(text: Option<String>, attempts: usize) -> Self {
        Self {
            success: true,
            text,
            category: None,
            message: None,
            retryable: None,
            attempts,
            http_status: None,
        }
    }

    fn failure(failure: ApiFailure, attempts: usize) -> Self {
        Self {
            success: false,
            text: None,
            category: Some(failure.category.to_owned()),
            message: Some(failure.message),
            retryable: Some(failure.retryable),
            attempts,
            http_status: failure.http_status,
        }
    }

    fn local_failure(category: &'static str, message: impl Into<String>) -> Self {
        Self::failure(
            ApiFailure {
                category,
                message: message.into(),
                retryable: false,
                http_status: None,
                retry_after: None,
            },
            0,
        )
    }
}

fn failure_for_status(status: StatusCode, retry_after: Option<Duration>) -> ApiFailure {
    let code = status.as_u16();
    let (category, message, retryable) = match code {
        401 => ("invalid-key", "The AI provider rejected the saved API key. Check API Configuration.", false),
        403 => ("permission", "This API key does not have permission to use the selected model.", false),
        404 => ("model-unavailable", "The selected model is unavailable. Check the model identifier.", false),
        408 => ("timeout", "The AI provider timed out. Try again.", true),
        429 => ("quota", "The AI provider quota or rate limit was reached. Try again later.", true),
        500..=599 => ("server", "The AI provider is temporarily unavailable. Try again shortly.", true),
        _ => ("request", "The AI provider rejected the request. Check the model and request.", false),
    };
    ApiFailure {
        category,
        message: message.to_owned(),
        retryable,
        http_status: Some(code),
        retry_after,
    }
}

fn network_failure(timed_out: bool) -> ApiFailure {
    ApiFailure {
        category: if timed_out { "timeout" } else { "network" },
        message: if timed_out {
            "The AI provider did not respond before the request deadline. Try again.".into()
        } else {
            "Could not reach the AI provider. Check the network connection and try again.".into()
        },
        retryable: true,
        http_status: None,
        retry_after: None,
    }
}

fn system_instruction(mode: &str) -> Option<&'static str> {
    match mode {
        "code-assistance" => Some(
            "Act as a practical programming assistant. Explain the issue, propose a focused solution, and provide code when useful. Do not claim to have run code.",
        ),
        "code-review" => Some(
            "Act as a careful code reviewer. Identify concrete bugs, security risks, and missing tests. Prioritize findings by severity, cite relevant code locations when provided, and do not claim to have executed code.",
        ),
        "bug-fix" => Some(
            "Act as a software debugging and bug-fixing assistant. Analyze the reported bug, explain the root cause clearly, and provide a focused solution. Use a devtex-edit block when exact file changes are requested.",
        ),
        "code-edit" => Some(
            "Act as a code refactoring and editing assistant. Provide focused code changes with exact search and replace snippets in a devtex-edit block.",
        ),
        _ => None,
    }
}

fn validate_request(request: ChatRequest) -> Result<(Vec<ChatMessage>, String), String> {
    if request.messages.is_empty() || request.messages.len() > MAX_MESSAGES {
        return Err(format!(
            "Conversation must contain between 1 and {MAX_MESSAGES} messages."
        ));
    }
    let mode = request.mode.unwrap_or_else(|| "chat".into());
    if !["chat", "code-assistance", "code-review", "bug-fix", "code-edit"].contains(&mode.as_str()) {
        return Err("Choose a valid AI mode.".into());
    }

    let mut total_length = 0usize;
    let mut messages = Vec::with_capacity(request.messages.len());
    for message in request.messages {
        if !["user", "assistant"].contains(&message.role.as_str()) {
            return Err("Conversation contains an invalid message role.".into());
        }
        let text = message.text.trim().to_owned();
        if text.is_empty() || text.len() > MAX_MESSAGE_LENGTH {
            return Err("Messages must contain 1 to 8,000 characters.".into());
        }
        total_length = total_length.saturating_add(text.len());
        if total_length > MAX_CONVERSATION_LENGTH {
            return Err("Conversation is too long. Start a new chat.".into());
        }
        messages.push(ChatMessage {
            role: message.role,
            text,
        });
    }
    if messages.last().map(|message| message.role.as_str()) != Some("user") {
        return Err("The final conversation message must be from the user.".into());
    }
    let _project_context = request.project_path;
    Ok((messages, mode))
}

fn provider_endpoint(provider: &str) -> Result<&'static str, ApiFailure> {
    match provider {
        "gemini" => Ok("https://generativelanguage.googleapis.com/v1beta/models/"),
        "groq" => Ok("https://api.groq.com/openai/v1/chat/completions"),
        "openai" => Ok("https://api.openai.com/v1/chat/completions"),
        _ => Err(ApiFailure {
            category: "request",
            message: "Unsupported AI provider.".into(),
            retryable: false,
            http_status: None,
            retry_after: None,
        }),
    }
}

fn build_body(
    provider: &str,
    model: &str,
    messages: &[ChatMessage],
    mode: &str,
    test: bool,
) -> Value {
    let system = system_instruction(mode);
    let max_tokens = if test { 4 } else { 4096 };
    if provider == "gemini" {
        let contents: Vec<Value> = messages
            .iter()
            .map(|message| {
                json!({
                    "role": if message.role == "assistant" { "model" } else { "user" },
                    "parts": [{ "text": message.text.as_str() }]
                })
            })
            .collect();
        let mut body = json!({
            "contents": contents,
            "generationConfig": {
                "temperature": if test { 0.0 } else { 0.2 },
                "maxOutputTokens": max_tokens
            }
        });
        if let Some(instruction) = system {
            body["systemInstruction"] = json!({
                "parts": [{ "text": instruction }]
            });
        }
        body
    } else {
        let mut request_messages = Vec::with_capacity(
            messages.len() + if system.is_some() { 1 } else { 0 },
        );
        if let Some(instruction) = system {
            request_messages.push(json!({ "role": "system", "content": instruction }));
        }
        request_messages.extend(messages.iter().map(|message| {
            json!({ "role": message.role.as_str(), "content": message.text.as_str() })
        }));

        let mut body = json!({
            "model": model,
            "messages": request_messages,
            "temperature": if test { 0.0 } else { 0.2 }
        });
        if model.starts_with("o1") || model.starts_with("o3") {
            body["max_completion_tokens"] = json!(max_tokens);
        } else {
            body["max_tokens"] = json!(max_tokens);
        }
        body
    }
}

fn extract_response(provider: &str, payload: &Value) -> (String, bool) {
    if provider == "gemini" {
        let candidates = payload.get("candidates").and_then(Value::as_array);
        let candidate = candidates.and_then(|items| items.first());
        let parts = candidate
            .and_then(|item| item.get("content"))
            .and_then(|content| content.get("parts"))
            .and_then(Value::as_array);
        let text = parts
            .into_iter()
            .flatten()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("");
        let truncated = candidate
            .and_then(|item| item.get("finishReason"))
            .and_then(Value::as_str)
            == Some("MAX_TOKENS");
        (text.trim().to_owned(), truncated)
    } else {
        let choice = payload
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|items| items.first());
        let text = choice
            .and_then(|item| item.get("message"))
            .and_then(|message| message.get("content"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let truncated = choice
            .and_then(|item| item.get("finish_reason"))
            .and_then(Value::as_str)
            == Some("length");
        (text, truncated)
    }
}

async fn request_once(
    client: &Client,
    provider: &str,
    model: &str,
    secret: &Zeroizing<String>,
    messages: &[ChatMessage],
    mode: &str,
    test: bool,
) -> Result<String, ApiFailure> {
    let endpoint = provider_endpoint(provider)?;
    let url = if provider == "gemini" {
        format!("{endpoint}{model}:generateContent")
    } else {
        endpoint.to_owned()
    };

    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    if provider == "gemini" {
        let mut value = HeaderValue::from_str(secret.as_str()).map_err(|_| ApiFailure {
            category: "credential",
            message: "The saved API key has an invalid header format.".into(),
            retryable: false,
            http_status: None,
            retry_after: None,
        })?;
        value.set_sensitive(true);
        headers.insert("x-goog-api-key", value);
    } else {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", secret.as_str()))
            .map_err(|_| ApiFailure {
                category: "credential",
                message: "The saved API key has an invalid header format.".into(),
                retryable: false,
                http_status: None,
                retry_after: None,
            })?;
        value.set_sensitive(true);
        headers.insert(AUTHORIZATION, value);
    }

    let body = build_body(provider, model, messages, mode, test);
    let response = client
        .post(url)
        .headers(headers)
        .json(&body)
        .send()
        .await
        .map_err(|error| network_failure(error.is_timeout()))?;

    let status = response.status();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .map(|seconds| Duration::from_secs(seconds.min(30)));

    if !status.is_success() {
        return Err(failure_for_status(status, retry_after));
    }
    if response.content_length().is_some_and(|length| length > MAX_RESPONSE_BYTES) {
        return Err(ApiFailure {
            category: "unknown",
            message: "The AI provider response exceeded the response-size safety limit.".into(),
            retryable: false,
            http_status: Some(status.as_u16()),
            retry_after: None,
        });
    }

    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ApiFailure {
        category: "network",
        message: "Could not read the AI provider response.".into(),
        retryable: true,
        http_status: None,
        retry_after: None,
    })? {
        if bytes.len().saturating_add(chunk.len()) as u64 > MAX_RESPONSE_BYTES {
            return Err(ApiFailure {
                category: "unknown",
                message: "The AI provider response exceeded the response-size safety limit.".into(),
                retryable: false,
                http_status: Some(status.as_u16()),
                retry_after: None,
            });
        }
        bytes.extend_from_slice(&chunk);
    }

    let payload: Value = serde_json::from_slice(&bytes).map_err(|_| ApiFailure {
        category: "unknown",
        message: "The AI provider returned an invalid response.".into(),
        retryable: false,
        http_status: Some(status.as_u16()),
        retry_after: None,
    })?;
    let (text, truncated) = extract_response(provider, &payload);
    if text.is_empty() {
        return Err(ApiFailure {
            category: "unknown",
            message: "The AI provider returned an empty response. Try again.".into(),
            retryable: true,
            http_status: Some(status.as_u16()),
            retry_after: None,
        });
    }

    let mut text: String = text.chars().take(MAX_RESPONSE_LENGTH).collect();
    if truncated {
        text.push_str("\n\n[Note: Response reached the maximum output token limit.]");
    }
    Ok(text)
}

async fn request_with_retries(
    provider: &str,
    model: &str,
    secret: &Zeroizing<String>,
    messages: &[ChatMessage],
    mode: &str,
    test: bool,
) -> (Result<String, ApiFailure>, usize) {
    let client = match Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(REQUEST_TIMEOUT)
        // Never forward provider credentials to a redirected host.
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(client) => client,
        Err(_) => {
            return (
                Err(ApiFailure {
                    category: "network",
                    message: "Could not initialize the secure AI network client.".into(),
                    retryable: false,
                    http_status: None,
                    retry_after: None,
                }),
                0,
            );
        }
    };

    let deadline = if test { TEST_DEADLINE } else { CHAT_DEADLINE };
    let started = Instant::now();
    let mut attempts = 0;
    let mut last_failure = None;

    while attempts < MAX_ATTEMPTS {
        let remaining = deadline.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            break;
        }
        attempts += 1;
        let timeout = REQUEST_TIMEOUT.min(remaining);
        let result = tokio::time::timeout(
            timeout,
            request_once(&client, provider, model, secret, messages, mode, test),
        )
        .await;

        match result {
            Ok(Ok(text)) => return (Ok(text), attempts),
            Ok(Err(failure)) => {
                let should_retry = failure.retryable && attempts < MAX_ATTEMPTS;
                let delay = failure
                    .retry_after
                    .unwrap_or_else(|| Duration::from_secs(attempts as u64));
                last_failure = Some(failure);
                if !should_retry || started.elapsed().saturating_add(delay) >= deadline {
                    break;
                }
                tokio::time::sleep(delay).await;
            }
            Err(_) => {
                last_failure = Some(network_failure(true));
                if attempts == MAX_ATTEMPTS
                    || started.elapsed().saturating_add(Duration::from_secs(1)) >= deadline
                {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }

    (
        Err(last_failure.unwrap_or_else(|| network_failure(true))),
        attempts,
    )
}

async fn run_request(settings_path: &Path, request: ChatRequest, test: bool) -> AiResult {
    let (messages, mode) = match validate_request(request) {
        Ok(value) => value,
        Err(message) => return AiResult::local_failure("request", message),
    };

    let preferences = match settings::load_preferences(settings_path) {
        Ok(value) => value,
        Err(error) => {
            return AiResult::local_failure(
                "request",
                format!("Could not load AI provider settings: {error}"),
            );
        }
    };
    let provider = preferences.ai_provider.as_str();
    let model = if provider == "gemini" {
        preferences.gemini_model.as_str()
    } else {
        preferences
            .provider_models
            .get(provider)
            .map(String::as_str)
            .unwrap_or(preferences.gemini_model.as_str())
    };

    let secret = match credentials::read_secret(provider) {
        Ok(value) => value,
        Err(message) => return AiResult::local_failure("credential", message),
    };

    let (result, attempts) = request_with_retries(
        provider,
        model,
        &secret,
        &messages,
        &mode,
        test,
    )
    .await;

    match result {
        Ok(text) => AiResult::success(if test { None } else { Some(text) }, attempts),
        Err(failure) => AiResult::failure(failure, attempts),
    }
}

pub async fn chat(settings_path: &Path, request: ChatRequest) -> AiResult {
    run_request(settings_path, request, false).await
}

pub async fn test_connection(settings_path: &Path) -> AiResult {
    run_request(
        settings_path,
        ChatRequest {
            messages: vec![ChatMessage {
                role: "user".into(),
                text: "Reply only OK.".into(),
            }],
            mode: Some("chat".into()),
            project_path: None,
        },
        true,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_validation_enforces_message_and_mode_limits() {
        let valid = ChatRequest {
            messages: vec![ChatMessage {
                role: "user".into(),
                text: "Hello".into(),
            }],
            mode: Some("chat".into()),
            project_path: None,
        };
        assert!(validate_request(valid).is_ok());

        let invalid = ChatRequest {
            messages: vec![ChatMessage {
                role: "assistant".into(),
                text: "Hello".into(),
            }],
            mode: Some("chat".into()),
            project_path: None,
        };
        assert!(validate_request(invalid).is_err());
    }

    #[test]
    fn system_prompts_are_limited_to_known_modes() {
        assert!(system_instruction("code-review").is_some());
        assert!(system_instruction("bug-fix").is_some());
        assert!(system_instruction("unknown").is_none());
    }

    #[test]
    fn provider_failure_categories_are_stable() {
        assert_eq!(failure_for_status(StatusCode::UNAUTHORIZED, None).category, "invalid-key");
        assert_eq!(failure_for_status(StatusCode::TOO_MANY_REQUESTS, None).category, "quota");
        assert_eq!(failure_for_status(StatusCode::NOT_FOUND, None).category, "model-unavailable");
    }
}
