# mail

Sending e-mail in plain Rust: a message builder (RFC 5322, with MIME per RFC 2045-2047 and RFC 2231) and a blocking SMTP client (RFC 5321), over TLS 1.3 with the server's certificate checked. It uses the stack's own `crypto`, `tls` and `x509`, and no other crates.

| Module | What it does |
|---|---|
| `address` | `Mailbox`: reads `user@host`, `Name <user@host>` and lists of them with commas (RFC 5322 §3.4), and says where a mistake is and what it is |
| `message` | `Message`, `Attachment`, `build()`: writes the bytes of a message — `From`, `To`, `Cc`, `Subject`, `Date`, `Message-ID`, plain text and HTML as `multipart/alternative`, attachments as base64 in `multipart/mixed` |
| `encoding` | `base64` (RFC 4648), `quoted_printable` (RFC 2045 §6.7), `encoded_word` (RFC 2047), `extended_value` (RFC 2231) |
| `smtp` | `Client`, `Options`: a blocking SMTP conversation — `EHLO`, `MAIL FROM`, `RCPT TO`, `DATA` with dot-stuffing, `QUIT`, multiline replies, deadlines |
| `secure` | `Tls`, `TlsMode`: TLS from the first byte or by `STARTTLS`, and the rules for getting there |

## TLS

**TLS is on only when you ask for it**, with `Options::tls`. Without it everything crosses the network readable.

| Setting | How TLS begins | Usual port |
|---|---|---|
| `Tls::implicit(roots)` | With the first byte (RFC 8314) | 465 |
| `Tls::starttls(roots)` | After `EHLO`, with the command `STARTTLS` (RFC 3207) | 587, or 25 between servers |

The mode has to fit the port: the client does not guess, and does not try the other one.

- **The certificate is always checked.** Its chain must lead to one of the roots you give, it must be valid now, and it must be for the host given to `Client::connect`, or for `Tls::server_name` when that is set. There is no default set of roots (the system's store is not read) and no setting that skips a check. An empty `Roots` trusts nothing.
- **Never back to plain text.** A server that does not list `STARTTLS`, or refuses it, is `Error::NoTls`. A handshake that fails is `Error::Tls`. In each case only `EHLO` and `STARTTLS` have gone out in plain text: no password, no address, no message.
- **What came before the handshake counts for nothing after it.** `EHLO` is sent again inside TLS. Of the first answer, only whether it lists `STARTTLS` is used, and replies are read one byte at a time, so no buffer can carry one over.
- **Bytes after the `220` that answers `STARTTLS` are never read as SMTP.** Someone on the path could add replies there, to be read later as if the server had sent them encrypted (the class of CVE-2011-0411). Bytes that are there already when the `220` has been read are `Error::Protocol`, and no handshake starts. Bytes that come later are read as TLS, which they are not, so the handshake fails with `Error::Tls`.
- An end of the connection without TLS's `close_notify` is an error: `Error::Tls(Truncated)` in the handshake, and after it the same `Error::Io` as without TLS.
- TLS 1.3 only, with ChaCha20-Poly1305 or AES-128-GCM. A server that has only TLS 1.2 or only AES-256-GCM cannot be reached.

**A refusal before `STARTTLS` is not final.** A 4xx or 5xx in place of the greeting or to the first `EHLO` comes before the server has proved who it is, so anybody on the path can have sent it. It is `Error::RefusedBeforeTls` with the code and without the text, and `Error::code()` gives `None` for it. Don't give up a message because of it, not even after a 5xx.

## When a password is sent

`AUTH PLAIN` sends the password itself (base64 does not encrypt). It goes out only when one of these holds, and otherwise connecting fails with `Error::AuthNotAllowed`:

- the connection is **inside TLS**, with the certificate checked, or
- the peer address is **loopback** (`127.0.0.0/8` or `::1`), or
- the caller sets `Options::allow_cleartext_auth = true`. Only do this on a network you trust.

With `Options::tls` set, the last two change nothing: the password goes inside TLS or not at all.

## Addresses

`Message::build()` and `Client::send()` check every address, so a typing mistake is found before the server sees it. `Error::Address` has the byte where it is and the reason, and says which entry of `to` or `cc`, or which recipient, it is about:

```text
user@@host                      byte 5: an address has only one `@`
Name <user@host                 byte 15: the address has to end here with a `>`
John Q. Public <j@example.com>  byte 6: a name with a dot in it needs quotes, and an address has no white space around its dots (both are obsolete)
```

Some texts are refused before they are read as addresses, by an error without a place: an empty one, one with CR, LF or NUL, and in `send()` also one with a space, `<` or `>` (see "Injection prevention").

`from`, and each entry of `to` and `cc`, is one address. For a text with several, as a person types them, `Mailbox::parse_list` gives them one by one:

```rust
use mail::Mailbox;

let list = Mailbox::parse_list("bob@example.com, \"Smith, Alice\" <alice@example.com>")?;
assert_eq!(list[1].name(), Some("Smith, Alice"));
msg.to = list.iter().map(|mailbox| mailbox.to_string()).collect(); // with the names, for the header
let to: Vec<String> = list.iter().map(|mailbox| mailbox.address()).collect(); // without them, for `send`
```

To make one text of a name and an address, put the name in quotes, with `\` before each `"` and `\` in it.

| Part | What is taken |
|---|---|
| Name | Words, or text in quotes when it has a `,`, a `.` or another special character in it: `"Smith, Alice"`, with `\` before a `"` or a `\`. It need not be ASCII |
| Before the `@` | Letters, digits and ``!#$%&'*+-/=?^_`{\|}~`` with single dots between them, or text in quotes. ASCII only |
| Domain | Labels of letters, digits and hyphens, one or more, or an IP address as `[192.0.2.1]` or `[IPv6:2001:db8::1]`. ASCII only |

**Not taken,** though RFC 5322 has them: comments in parentheses, groups (`friends: a@example.com, b@example.com;`), white space beside the `@`, and the obsolete forms of its sections 4.1 and 4.4 (a route before the address, a dot in a name without quotes, white space around the dots of an address, a local part that is partly in quotes, empty places in a list). An encoded-word (anything with `=?`) is not taken either, neither before the `@` nor in a name, in quotes or not: give the name itself, and `build()` encodes it where it has to be. SMTP's empty address `<>` and `postmaster` without a domain are refused as well.

What comes after the `@` is checked for its form only. Whether the domain exists, and whether mail for the address arrives, only a server can tell.

## Injection prevention

- **Header injection**: a header value containing CR, LF or NUL is refused by `Message::build()`. It is never folded into a new header. An attachment's `filename` and `content_type` are checked the same way; `"` and `\` in a filename are escaped for the quoted-string, or percent-encoded with the rest of a non-ASCII name (RFC 2231).
- **Address headers** also refuse every other control character but the tab, and a `,` or `<` that is not in quotes cannot add an address to `From`, `To` or `Cc`: each value is one address or an error.
- **Command injection**: an SMTP address containing CR, LF, NUL, spaces or angle brackets is refused by `Client::send()`, even where a space, `<` or `>` stands in quotes and the address is a valid one. Any other text has to be an address, and what goes into the command is written from its parts.

## Limits

- What is before the `@` has at most **64 bytes** and an address **254** (RFC 5321 §4.5.3.1: a path has 256 with its `<` and `>`). A name has at most **1000 bytes** and a list **10,000 addresses**: these two are this crate's own.
- No line of a built message exceeds **998 bytes** (RFC 5322 §2.1.1). A header that cannot be folded within this limit is refused with `MessageError::LineTooLong`.
- Quoted-printable lines wrap at **76 characters** with a soft break.
- Base64 attachment lines wrap at **76 characters** (RFC 2045 §6.8).
- Message headers longer than **78 characters**, or **76** with encoded-words, are folded at their white space (RFC 5322 §2.2.3, RFC 2047 §2), address lists after a comma where possible. The headers of an attachment are not folded.
- Encoded-words are at most **67 characters** (RFC 2047 allows 75), so that the first one fits beside the header name; longer text is split into several encoded-words.
- SMTP reply lines are at most **512 bytes**.

## Example

```rust
use mail::{Client, Message, Options, Roots, Tls};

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

let mut roots = Roots::new();
roots.add_der(&std::fs::read("root.der")?)?; // the CA that signed the server's certificate

let mut options = Options::default();
options.timeout = std::time::Duration::from_secs(30);
options.tls = Some(Tls::starttls(std::sync::Arc::new(roots)));
options.auth = Some(("alice".to_string(), password));
let mut client = Client::connect("smtp.example.com", 587, options)?;
client.send("alice@example.com", &["bob@example.com".to_string()], &bytes)?;
// The server has taken the message. An error of quit() does not change that.
if let Err(error) = client.quit() {
    eprintln!("sent, but the connection did not end in order: {error}");
}
```

## When `send` fails

`Error::Server`, `Error::BadRequest` and `Error::Address` say that the server has not taken the message. After any other error (`Timeout`, `Io`, `Tls`, `Protocol`) nobody can tell: when the connection is cut or the time runs out after the end of the message was sent, the server may have taken it, and only its answer is missing. **Sending again can then deliver the message twice.** Set `Message::message_id` yourself and keep it for the second try, so that the copies can be told to be the same message.

## What it does not do

- **Client certificates**, and `STARTTLS` "if the server has it": with `Options::tls` it is TLS or an error.
- **Reading the clock** for a message: the `Date` header is given by the caller. (The clock is read for the validity of a certificate.)
- **Message-ID**: when `message_id` is `None`, one is made from the time, the process id and a counter, with the domain of `From`. Set your own if you must find the message again.
- **MIME boundary randomness**: boundaries are deterministic (`=_mail_alt_boundary_=`, `=_mail_mixed_boundary_=`) with underscores appended if they appear in the content. They are unique within the message but predictable across messages.
- **Addresses that are not ASCII** (`jörg@example.com`): they need the extension SMTPUTF8 (RFC 6531). For a domain, give its `xn--` form. A name need not be ASCII: `build()` then writes it as encoded-words, without its quotes and escaping backslashes.
- **Attachment content types**: `content_type` is written as given (after the injection checks), even when it is not ASCII. The caller is responsible for valid syntax.
- **SMTP extensions** beyond `STARTTLS` and `AUTH PLAIN`: no `8BITMIME`, `SIZE`, `PIPELINING`, etc. The client sends `EHLO` and looks for `STARTTLS` alone in the reply. `AUTH PLAIN` is sent whether or not the server lists it.

## Tests

`stack/test.sh mail`. They check the RFC 4648 base64 test vectors, addresses (names in quotes and with commas, lists, the place and the reason of more than a hundred mistakes, the limits, and that whatever is put into an address comes out as one address), base64 and quoted-printable wrapping, encoded-word limits and escaping, header folding, the message builder (required headers, MIME structure, injection refusal including attachment fields, line limits, boundary collisions), and the SMTP client against a fake server thread (full conversation, dot-stuffing, the DATA terminator, server error codes, address refusal, multiline replies, the AUTH PLAIN loopback rule).

For TLS the fake server speaks TLS 1.3 with `tls::ServerConnection` and certificates that the tests make. In both modes they check a whole message, a wrong name, an unknown root, no roots, a forged and an expired certificate, a server that answers the handshake in plain text, the clean end of `quit`, and when a password may be sent. For `STARTTLS` they check a server that does not list it, one that refuses it, a refusal before it, bytes after the `220`, that a refused `EHLO` inside TLS is not made good by the one from before, and a server that sends a byte now and then. `stack/controls.py mail` plants a bug in each of these guards and requires that its test fails.
