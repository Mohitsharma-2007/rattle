# mail

Sending e-mail in plain Rust: a message builder (RFC 5322, with MIME per RFC 2045-2047 and RFC 2231) and a blocking SMTP client (RFC 5321). Standard library only, no crates, no TLS.

| Module | What it does |
|---|---|
| `message` | `Message`, `Attachment`, `build()`: writes the bytes of a message — `From`, `To`, `Cc`, `Subject`, `Date`, `Message-ID`, plain text and HTML as `multipart/alternative`, attachments as base64 in `multipart/mixed` |
| `encoding` | `base64` (RFC 4648), `quoted_printable` (RFC 2045 §6.7), `encoded_word` (RFC 2047), `extended_value` (RFC 2231) |
| `smtp` | `Client`, `Options`: a blocking SMTP conversation — `EHLO`, `MAIL FROM`, `RCPT TO`, `DATA` with dot-stuffing, `QUIT`, multiline replies, deadlines |

## Security: there is no TLS

The SMTP client speaks **plain TCP**. There is no TLS, no STARTTLS, no encryption of any kind. A password sent with `AUTH PLAIN` crosses the network in **clear text** (base64 does not encrypt).

`AUTH PLAIN` is therefore only allowed when:

- the peer address is **loopback** (`127.0.0.0/8` or `::1`), or
- the caller sets `Options::allow_cleartext_auth = true` explicitly.

Do not use this crate to send credentials across an untrusted network. For anything beyond loopback, use a tunnel (SSH, VPN) or wait for TLS support in the stack.

## Injection prevention

- **Header injection**: a header value containing CR, LF or NUL is refused by `Message::build()`. It is never folded into a new header. An attachment's `filename` and `content_type` are checked the same way; `"` and `\` in a filename are escaped for the quoted-string, or percent-encoded with the rest of a non-ASCII name (RFC 2231).
- **Command injection**: an SMTP address containing CR, LF, spaces or angle brackets is refused by `Client::send()`. It is never sent as part of a command.

## Limits

- No line of a built message exceeds **998 bytes** (RFC 5322 §2.1.1). A header that cannot be folded within this limit is refused with `MessageError::LineTooLong`.
- Quoted-printable lines wrap at **76 characters** with a soft break.
- Base64 attachment lines wrap at **76 characters** (RFC 2045 §6.8).
- Message headers longer than **78 characters**, or **76** with encoded-words, are folded at their white space (RFC 5322 §2.2.3, RFC 2047 §2), address lists after a comma where possible. The headers of an attachment are not folded.
- Encoded-words are at most **67 characters** (RFC 2047 allows 75), so that the first one fits beside the header name; longer text is split into several encoded-words.
- SMTP reply lines are at most **512 bytes**.

## Example

```rust
use mail::{Message, Client, Options};

let msg = Message {
    from: "alice@example.com".to_string(),
    to: vec!["bob@example.com".to_string()],
    cc: vec![],
    subject: "Hello".to_string(),
    date: "Mon, 01 Jan 2024 12:00:00 +0000".to_string(),
    message_id: None,
    text: Some("Hello, Bob!".to_string()),
    html: Some("<p>Hello, Bob!</p>".to_string()),
    attachments: vec![],
};
let bytes = msg.build()?;

let mut options = Options::default();
options.timeout = std::time::Duration::from_secs(30);
let mut client = Client::connect("smtp.example.com", 25, options)?;
client.send("alice@example.com", &["bob@example.com".to_string()], &bytes)?;
client.quit()?;
```

## What it does not do

- **TLS / STARTTLS**: there is none. See the security note above.
- **Reading the clock**: the `Date` header is given by the caller.
- **Message-ID**: when `message_id` is `None`, one is made from the time, the process id and a counter, with the domain of `From`. Set your own if you must find the message again.
- **MIME boundary randomness**: boundaries are deterministic (`=_mail_alt_boundary_=`, `=_mail_mixed_boundary_=`) with underscores appended if they appear in the content. They are unique within the message but predictable across messages.
- **Address parsing**: `From`, `To`, `Cc` are passed through as given (after injection checks and encoded-word encoding; in `Name <addr>` only the display name is encoded, without its quotes and escaping backslashes, and a non-ASCII addr-spec is refused — RFC 2047 section 5 forbids an encoded-word in an addr-spec). The caller is responsible for valid address syntax.
- **Attachment content types**: `content_type` is written as given (after the injection checks), even when it is not ASCII. The caller is responsible for valid syntax.
- **SMTP extensions** beyond `AUTH PLAIN`: no `8BITMIME`, `SIZE`, `PIPELINING`, etc. The client sends `EHLO` and reads the reply but does not act on the extensions.

## Tests

`stack/test.sh mail`. They check the RFC 4648 base64 test vectors, base64 and quoted-printable wrapping, encoded-word limits and escaping, header folding, the message builder (required headers, MIME structure, injection refusal including attachment fields, line limits, boundary collisions), and the SMTP client against a fake server thread (full conversation, dot-stuffing, the DATA terminator, server error codes, address refusal, multiline replies, the AUTH PLAIN loopback rule).
