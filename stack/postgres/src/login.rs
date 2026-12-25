//! Signing in, as a state machine with no I/O: the caller feeds it each
//! message from the server and sends what it asks to send.
//!
//! The order is the one in "Message Flow, Start-up" of the PostgreSQL docs:
//! an authentication request (or `AuthenticationOk` at once), then for
//! SCRAM `SASLContinue` and `SASLFinal`, then `AuthenticationOk`, then
//! `ParameterStatus` and `BackendKeyData` until `ReadyForQuery`.
//!
//! What it keeps, each with a test:
//! - A clear-text or MD5 password request is refused with a text that says
//!   why: there is no TLS yet, so either one would be readable on the
//!   network (MD5 only hides it as a hash that is itself good enough to log in).
//! - After the client has started SCRAM, `AuthenticationOk` counts only once
//!   the server's signature has been verified. A server that says "ok" at
//!   that point has not proved it knows the password.
//! - Over TLS (`over_tls`) the proof is bound to the server's certificate when the server offers
//!   `SCRAM-SHA-256-PLUS`, and when it does not the client says that it saw no offer, so that a server that made
//!   one refuses. When the binding is required, no offer ends the sign-in before anything of the password is sent,
//!   and so does a server that asks for no password.
//! - Every message that does not fit the moment is a protocol error.

use crate::base64;
use crate::binding::{self, ChannelBinding};
use crate::error::Error;
use crate::frontend;
use crate::message::{Backend, TxStatus};
use crate::scram::{self, Awaiting, Scram};
use crate::NonceSource;

enum State {
    /// Waiting for the first authentication message.
    Start,
    /// The first SCRAM message is sent.
    SaslSent(Scram),
    /// The proof is sent.
    ProofSent(Awaiting),
    /// The server's signature checked out; `AuthenticationOk` must come next.
    Verified,
    /// Signed in; waiting for `ReadyForQuery`.
    SignedIn,
    Failed,
}

/// The TLS connection that a sign-in runs over.
struct Channel {
    /// The server's certificate, DER.
    certificate: Vec<u8>,
    require_binding: bool,
}

pub struct Login {
    password: Option<String>,
    nonce: NonceSource,
    max_iterations: u32,
    channel: Option<Channel>,
    state: State,
    pub params: Vec<(String, String)>,
    pub key: Option<(i32, Vec<u8>)>,
}

/// What the caller does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Write these bytes, then read the next message.
    Send(Vec<u8>),
    /// Read the next message.
    Continue,
    /// Signed in and ready, with the status `ReadyForQuery` gave.
    Ready(TxStatus),
}

impl Login {
    pub fn new(password: Option<String>, nonce: NonceSource, max_iterations: u32) -> Login {
        Login { password, nonce, max_iterations, channel: None, state: State::Start, params: Vec::new(), key: None }
    }

    /// Signs in over a TLS connection whose server presented `certificate` (DER). `require_binding`: only with a
    /// password that is bound to it.
    pub fn over_tls(mut self, certificate: Vec<u8>, require_binding: bool) -> Login {
        self.channel = Some(Channel { certificate, require_binding });
        self
    }

    fn requires_binding(&self) -> bool {
        self.channel.as_ref().is_some_and(|channel| channel.require_binding)
    }

    /// The mechanism to use of those that the server offers, and what to say about channel binding.
    fn choose(&self, mechanisms: &[String]) -> Result<(&'static str, ChannelBinding), Error> {
        let offered = |name: &str| mechanisms.iter().any(|m| m == name);
        if let Some(channel) = &self.channel
            && offered(scram::MECHANISM_PLUS)
        {
            let hash = binding::server_end_point(&channel.certificate)?;
            return Ok((scram::MECHANISM_PLUS, ChannelBinding::ServerEndPoint(hash)));
        }
        if self.requires_binding() {
            return Err(Error::Auth("channel binding is required and the server does not offer SCRAM-SHA-256-PLUS"));
        }
        if !offered(scram::MECHANISM) {
            return Err(Error::Unsupported("the server offers no SASL mechanism but SCRAM-SHA-256 variants this client lacks"));
        }
        Ok((scram::MECHANISM, if self.channel.is_some() { ChannelBinding::NotOffered } else { ChannelBinding::NoTls }))
    }

    pub fn on_message(&mut self, message: Backend) -> Result<Step, Error> {
        let result = self.step(message);
        if result.is_err() {
            self.state = State::Failed;
        }
        result
    }

    fn step(&mut self, message: Backend) -> Result<Step, Error> {
        match message {
            Backend::Error(e) => return Err(Error::Server(e)),
            Backend::Notice(_) | Backend::NegotiateProtocolVersion => return Ok(Step::Continue),
            _ => {}
        }
        match (std::mem::replace(&mut self.state, State::Failed), message) {
            (State::Start, Backend::AuthOk) if self.requires_binding() => {
                Err(Error::Auth("channel binding is required and the server asked for no password"))
            }
            (State::Start, Backend::AuthOk) => {
                self.state = State::SignedIn;
                Ok(Step::Continue)
            }
            (State::Start, Backend::AuthCleartext) => Err(Error::Unsupported(
                "the server asked for a clear-text password; with no TLS the password would cross the network readable (set the server to scram-sha-256)",
            )),
            (State::Start, Backend::AuthMd5) => Err(Error::Unsupported(
                "the server asked for an MD5 password; MD5 is weak and, with no TLS, the hash would be all an eavesdropper needs (set the server to scram-sha-256)",
            )),
            (State::Start, Backend::AuthOther(_)) => Err(Error::Unsupported(
                "the server asked for an authentication method this client does not have (only SCRAM-SHA-256)",
            )),
            (State::Start, Backend::AuthSasl(mechanisms)) => {
                let (mechanism, binding) = self.choose(&mechanisms)?;
                if self.password.is_none() {
                    return Err(Error::Auth("the server wants a password and none was given"));
                }
                let mut random = [0u8; 18];
                (self.nonce)(&mut random).map_err(|e| Error::Io(e.kind()))?;
                // 18 bytes make 24 base64 characters, with no comma.
                let (scram, first) = Scram::start("", &base64::encode(&random), binding);
                self.state = State::SaslSent(scram);
                Ok(Step::Send(frontend::sasl_initial(mechanism, first.as_bytes())?))
            }
            (State::SaslSent(scram), Backend::AuthSaslContinue(data)) => {
                let text = std::str::from_utf8(&data).map_err(|_| Error::Auth("the server's first message is not text"))?;
                let password = self.password.as_deref().unwrap_or("");
                let (awaiting, last) = scram.respond(text, password.as_bytes(), self.max_iterations)?;
                self.state = State::ProofSent(awaiting);
                Ok(Step::Send(frontend::sasl_response(last.as_bytes())?))
            }
            (State::ProofSent(awaiting), Backend::AuthSaslFinal(data)) => {
                let text = std::str::from_utf8(&data).map_err(|_| Error::Auth("the server's last message is not text"))?;
                awaiting.verify(text)?;
                self.state = State::Verified;
                Ok(Step::Continue)
            }
            (State::Verified, Backend::AuthOk) => {
                self.state = State::SignedIn;
                Ok(Step::Continue)
            }
            (State::SignedIn, Backend::ParameterStatus { name, value }) => {
                self.state = State::SignedIn;
                self.params.push((name, value));
                Ok(Step::Continue)
            }
            (State::SignedIn, Backend::BackendKeyData { pid, key }) => {
                self.state = State::SignedIn;
                self.key = Some((pid, key));
                Ok(Step::Continue)
            }
            (State::SignedIn, Backend::ReadyForQuery(status)) => {
                self.state = State::SignedIn;
                Ok(Step::Ready(status))
            }
            (State::Failed, _) => Err(Error::Unusable),
            _ => Err(Error::Protocol("a message that does not belong at this point of signing in")),
        }
    }
}
