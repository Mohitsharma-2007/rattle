//! What is said to a model and what comes back, as the "chat completions"
//! API writes them in JSON.
//!
//! Owns: `Chat` and its request body, `Answer` and how it is read, and the
//! parts that a streamed answer shares with a whole one.
//! Never absorbs: the connection (`lib.rs`) or events (`stream.rs`).

use crate::Error;
use json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Instructions from the program, which the model is to follow.
    System,
    User,
    /// An earlier answer of the model.
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

impl Message {
    pub fn new(role: Role, text: &str) -> Message {
        Message { role, text: text.to_string() }
    }
}

/// A conversation, and how the model is to go on with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chat {
    /// The name that the service gives the model.
    pub model: String,
    pub messages: Vec<Message>,
    /// The most tokens to write; the service's own limit when `None`.
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    /// Fields that only some services know, sent as they are.
    pub extra: Vec<(String, Value)>,
}

/// The fields that `Chat` writes itself.
const OURS: [&str; 5] = ["model", "messages", "stream", "max_tokens", "temperature"];

impl Chat {
    pub fn new(model: &str, messages: Vec<Message>) -> Chat {
        Chat { model: model.to_string(), messages, max_tokens: None, temperature: None, extra: Vec::new() }
    }

    /// The body of the request.
    pub fn to_json(&self, stream: bool) -> Result<String, Error> {
        let messages = self.messages.iter().map(|message| {
            let role = match message.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            object(&[("role", Value::String(role.to_string())), ("content", Value::String(message.text.clone()))])
        });
        let mut fields = vec![
            ("model".to_string(), Value::String(self.model.clone())),
            ("messages".to_string(), Value::Array(messages.collect())),
            ("stream".to_string(), Value::Bool(stream)),
        ];
        if let Some(most) = self.max_tokens {
            fields.push(("max_tokens".to_string(), Value::Number(most.into())));
        }
        if let Some(temperature) = self.temperature {
            // JSON has no such number, and `null` would mean the default.
            if !temperature.is_finite() {
                return Err(Error::BadRequest("the temperature is not a finite number"));
            }
            fields.push(("temperature".to_string(), Value::Number(temperature)));
        }
        for (name, value) in &self.extra {
            if OURS.contains(&name.as_str()) || fields.iter().any(|(known, _)| known == name) {
                return Err(Error::BadRequest("an extra field that is written already"));
            }
            fields.push((name.clone(), value.clone()));
        }
        Ok(json::encode(&Value::Object(fields.into())))
    }
}

fn object(fields: &[(&str, Value)]) -> Value {
    Value::Object(fields.iter().map(|(name, value)| (name.to_string(), value.clone())).collect())
}

/// Why the model stopped writing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// It was finished.
    End,
    /// It reached the most tokens it may write: the text is not complete.
    Length,
    /// The service's filter left something out.
    Filter,
    /// Another reason, in the service's own word.
    Other(String),
}

impl Stop {
    fn read(word: &str) -> Stop {
        match word {
            "stop" => Stop::End,
            "length" => Stop::Length,
            "content_filter" => Stop::Filter,
            other => Stop::Other(other.to_string()),
        }
    }
}

/// What the service counted, which is what it bills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

impl Usage {
    pub(crate) fn read(answer: &Value) -> Option<Usage> {
        let usage = answer.get("usage")?;
        let count = |name: &str| usage.get(name)?.as_f64().filter(|n| *n >= 0.0).map(|n| n as u64);
        Some(Usage { prompt_tokens: count("prompt_tokens")?, completion_tokens: count("completion_tokens")? })
    }
}

/// A whole answer. Only its text is read: tool calls, a model's reasoning
/// and other parts that a service adds are left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// Empty when the model wrote no text, as when all its tokens went into
    /// reasoning.
    pub text: String,
    pub stop: Stop,
    /// `None` when the service did not say.
    pub usage: Option<Usage>,
}

impl Answer {
    pub fn read(body: &[u8]) -> Result<Answer, Error> {
        let answer = decode(body)?;
        let choice = choice(&answer).ok_or(Error::Malformed("no choice in the answer"))?;
        let message = choice.get("message").ok_or(Error::Malformed("no message in the answer"))?;
        let stop = stop(choice).ok_or(Error::Malformed("the answer does not say why it ends"))?;
        Ok(Answer { text: text(message)?.to_string(), stop, usage: Usage::read(&answer) })
    }
}

pub(crate) fn decode(body: &[u8]) -> Result<Value, Error> {
    let text = std::str::from_utf8(body).map_err(|_| Error::Malformed("not UTF-8"))?;
    json::decode(text).map_err(|_| Error::Malformed("not JSON"))
}

/// The first choice. A service can be asked for several; the others are
/// left out, and in a stream they come mixed with the first.
pub(crate) fn choice(answer: &Value) -> Option<&Value> {
    let Some(Value::Array(choices)) = answer.get("choices") else { return None };
    choices.iter().find(|choice| choice.get("index").and_then(Value::as_f64).unwrap_or(0.0) == 0.0)
}

pub(crate) fn stop(choice: &Value) -> Option<Stop> {
    choice.get("finish_reason").and_then(Value::as_str).map(Stop::read)
}

/// The text of a message, or of the piece of one that a stream sends.
pub(crate) fn text(message: &Value) -> Result<&str, Error> {
    if !matches!(message, Value::Object(_)) {
        return Err(Error::Malformed("the message or delta is not an object"));
    }
    match message.get("content") {
        None | Some(Value::Null) => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(Error::Malformed("the content is not text")),
    }
}

/// The reason in the body of an error: `{"error": {"message": ...}}`, or a
/// `message` or an `error` that is the text itself. Empty when there is none.
pub(crate) fn reason(body: &[u8]) -> String {
    decode(body).map(|body| reason_in(&body)).unwrap_or_default()
}

pub(crate) fn reason_in(body: &Value) -> String {
    let error = body.get("error").unwrap_or(body);
    error.get("message").and_then(Value::as_str).or(error.as_str()).unwrap_or("").to_string()
}
