//! A ClientHello maker for the tests. It does not use `client_hello.rs`: it
//! writes the bytes of RFC 9846 section 4.2.2 by hand, so that a test of the
//! reader is not a test of the code against itself.

use crate::extension::{self, types, KeyShareEntry};

/// The parts of a ClientHello body, each a plain value that a test can change.
#[derive(Clone, Debug)]
pub struct Hello {
    pub legacy_version: u16,
    pub random: Vec<u8>,
    pub session_id: Vec<u8>,
    pub suites: Vec<u8>,
    pub compression: Vec<u8>,
    /// Extensions in order, as type and data.
    pub extensions: Vec<(u16, Vec<u8>)>,
    /// False leaves out the extension block (a TLS 1.2 hello may).
    pub extension_block: bool,
    /// Bytes after the last field.
    pub trailing: Vec<u8>,
}

pub const X25519: u16 = 0x001d;
pub const SECP256R1: u16 = 0x0017;

impl Hello {
    /// A hello of a TLS 1.3 client with the extensions a server needs.
    pub fn tls13() -> Hello {
        let x = [0x11u8; 32];
        let p = [0x22u8; 65];
        Hello {
            legacy_version: 0x0303,
            random: (0..32).collect(),
            session_id: vec![0xaa; 32],
            suites: vec![0x13, 0x03, 0x13, 0x01],
            compression: vec![0],
            extensions: vec![
                (types::SERVER_NAME, extension::write_server_name("example.com").unwrap()),
                (types::SUPPORTED_GROUPS, extension::write_u16_list(&[X25519, SECP256R1]).unwrap()),
                (types::SIGNATURE_ALGORITHMS, extension::write_u16_list(&[0x0403, 0x0804]).unwrap()),
                (types::ALPN, extension::write_alpn(&[b"h2", b"http/1.1"]).unwrap()),
                (
                    types::KEY_SHARE,
                    extension::write_key_share_client(&[
                        KeyShareEntry { group: X25519, key_exchange: &x },
                        KeyShareEntry { group: SECP256R1, key_exchange: &p },
                    ])
                    .unwrap(),
                ),
                (types::SUPPORTED_VERSIONS, extension::write_supported_versions(&[0x0304, 0x0303]).unwrap()),
            ],
            extension_block: true,
            trailing: Vec::new(),
        }
    }

    pub fn set(&mut self, kind: u16, data: Vec<u8>) {
        match self.extensions.iter_mut().find(|(k, _)| *k == kind) {
            Some(entry) => entry.1 = data,
            None => self.extensions.push((kind, data)),
        }
    }

    pub fn remove(&mut self, kind: u16) {
        self.extensions.retain(|(k, _)| *k != kind);
    }

    /// Offers a PSK with this ticket, `psk_dhe_ke`, and a binder of zeros. The extension is the last one.
    pub fn offer_psk(&mut self, ticket: &[u8]) {
        self.set(types::PSK_KEY_EXCHANGE_MODES, vec![1, 1]);
        self.remove(types::PRE_SHARED_KEY);
        let mut data = ((ticket.len() + 6) as u16).to_be_bytes().to_vec();
        data.extend_from_slice(&(ticket.len() as u16).to_be_bytes());
        data.extend_from_slice(ticket);
        data.extend_from_slice(&[0, 0, 0, 0]);
        data.extend_from_slice(&[0, 33, 32]);
        data.extend_from_slice(&[0; 32]);
        self.extensions.push((types::PRE_SHARED_KEY, data));
    }

    /// The bytes of the body.
    pub fn body(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&self.legacy_version.to_be_bytes());
        b.extend_from_slice(&self.random);
        b.push(self.session_id.len() as u8);
        b.extend_from_slice(&self.session_id);
        b.extend_from_slice(&(self.suites.len() as u16).to_be_bytes());
        b.extend_from_slice(&self.suites);
        b.push(self.compression.len() as u8);
        b.extend_from_slice(&self.compression);
        if self.extension_block {
            let mut list = Vec::new();
            for (kind, data) in &self.extensions {
                list.extend_from_slice(&kind.to_be_bytes());
                list.extend_from_slice(&(data.len() as u16).to_be_bytes());
                list.extend_from_slice(data);
            }
            b.extend_from_slice(&(list.len() as u16).to_be_bytes());
            b.extend_from_slice(&list);
        }
        b.extend_from_slice(&self.trailing);
        b
    }

    /// The whole handshake message.
    pub fn message(&self) -> Vec<u8> {
        let body = self.body();
        let mut m = vec![1, (body.len() >> 16) as u8, (body.len() >> 8) as u8, body.len() as u8];
        m.extend(body);
        m
    }
}

pub use crate::testing::unhex;
