# ai-models

A client for AI models that a service hosts, called from a server. It speaks the "chat completions" API, which model servers such as vLLM and many hosted services share, and reads an answer whole or as it is written. Tracking: [#1431](https://github.com/openrattleorg/rattle/issues/1431).

```rust
use ai_models::{Chat, Client, Message, Role, Stop};

let client = Client::new("http://127.0.0.1:8000/v1")?;
let mut chat = Chat::new("ibm-granite/granite-4.2-3b", vec![Message::new(Role::User, "What is a café?")]);
chat.max_tokens = Some(200);

let answer = client.chat(&chat)?;
if answer.stop == Stop::Length {
    // The text is not complete: the model reached its limit.
}

for piece in client.stream(&chat)? {
    print!("{}", piece?);
}
```

A hosted service needs a key and the roots to trust: `Client::new("https://api.example.com/v1")?.with_key(&key).with_options(options)`, where `options.tls` holds the roots ([`client`](../client/README.md) says how to load them). Read the key from the environment or a secret store.

## What has been tried

The tests read answers that were recorded from vLLM 0.27.1: a whole one, a streamed one, both cut by a token limit, and a refusal. The answers that ask to slow down are written by hand after the HTTP standard, since nothing here can overload a service. By hand, the example above ran against that server, and `https://api.openai.com/v1` was reached over TLS and refused a request without a key (401), which was read as `Error::Refused`. **No answer of a hosted service has been read yet.** `client` speaks TLS 1.3 only and offers ChaCha20-Poly1305 first and AES-128-GCM second, so a service that has only TLS 1.2 or only AES-256-GCM cannot be reached.

## The properties it keeps

| What it keeps | Why |
|---|---|
| An answer that was cut off is `Error::Cut`, whole or streamed; a stream gives the pieces that came before it | Half an answer is never taken for all of it |
| An answer that reached its token limit has `Stop::Length` | The same, when the model and not the network stopped early |
| 429 and 503 are `Error::Busy`, with the seconds of `Retry-After` when there are any (a date there is not read); any other refusal is `Error::Refused` | Only the first is worth trying again |
| Nothing is sent again by itself | A second request costs money: the caller decides |
| `Options::timeout` (120 s) is for a whole answer; in a stream it is for the time until it starts and then for each wait, and `with_longest_stream` (10 min) is for all of it | A service that is silent, or that sends a byte now and then, cannot hold the caller |
| `Options::max_body` (10 MiB) is for all the bytes of an answer, streamed or not | A service cannot fill memory, or send for ever |
| A key goes over `http://` only to this machine, unless `allow_cleartext_key` is called | On a network, anyone on the way could read it |
| A key never appears in `Debug` output | Debug output ends up in logs |

## What it leaves out

- Only text is sent and read. Tool calls, images, a model's reasoning and its own refusals are not in `Answer`; when a model wrote only those, `text` is empty.
- Only the first choice is read.
- `Chat::extra` sends fields that this crate does not know, such as `stream_options` (`{"include_usage": true}` asks for the token counts of a stream) or `max_completion_tokens`, which some services want in place of `max_tokens`.
- A service with an API of its own needs its own request and answer.

```sh
stack/test.sh ai-models
```
