use crate::base32;
use crate::bearer::{self, Error, Refused as BearerRefused};
use crate::otp::{self, Algorithm, Totp};
use crate::password::{self, Refused, MIN_ITERATIONS};
use crate::token::{self, Failure, IssueError, KeyError, Keys, Policy};
use crypto::hmac_sha256;
use http::request::Request;
use json::Value;
use session::base64url;

// ---- password ----

const SALT: [u8; 16] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];

/// From Python: `hashlib.pbkdf2_hmac("sha256", b"correct horse", bytes(range(16)), 10000, 32)`.
const STORED: &str = "$pbkdf2-sha256$i=10000$AAECAwQFBgcICQoLDA0ODw$5RUHDgNTp9sBOWGYS4e6u57cz_Sq3_TQgaDP_8MW6L8";

#[test]
fn a_hash_is_the_text_python_writes_for_the_same_inputs() {
    assert_eq!(password::hash(b"correct horse", &SALT, MIN_ITERATIONS).unwrap(), STORED);
}

#[test]
fn the_right_password_verifies_and_any_other_does_not() {
    assert_eq!(password::verify(b"correct horse", STORED, 1_000_000), Ok(true));
    for wrong in [&b"correct hors"[..], b"correct horsf", b"Correct horse", b"", b"correct horse "] {
        assert_eq!(password::verify(wrong, STORED, 1_000_000), Ok(false), "{wrong:?}");
    }
}

#[test]
fn changing_any_bit_of_the_stored_hash_fails_the_password() {
    let hash = base64url::decode(STORED.rsplit('$').next().unwrap()).unwrap();
    for i in 0..hash.len() * 8 {
        let mut bad = hash.clone();
        bad[i / 8] ^= 1 << (i % 8);
        let stored = format!("{}${}", STORED.rsplit_once('$').unwrap().0, base64url::encode(&bad));
        assert_eq!(password::verify(b"correct horse", &stored, 1_000_000), Ok(false), "bit {i}");
    }
}

#[test]
fn hash_refuses_weak_iterations_bad_salts_and_huge_passwords() {
    assert_eq!(password::hash(b"pw", &SALT, MIN_ITERATIONS - 1), Err(Refused::Iterations));
    assert_eq!(password::hash(b"pw", &SALT[..15], MIN_ITERATIONS), Err(Refused::Salt));
    assert_eq!(password::hash(b"pw", &[0u8; 65], MIN_ITERATIONS), Err(Refused::Salt));
    assert!(password::hash(b"pw", &[0u8; 64], MIN_ITERATIONS).is_ok());
    assert_eq!(password::hash(&[b'a'; 4097], &SALT, MIN_ITERATIONS), Err(Refused::Password));
    // A password too long to hash is never one that matches.
    assert_eq!(password::verify(&[b'a'; 4097], STORED, 1_000_000), Ok(false));
}

#[test]
fn verify_refuses_any_text_hash_did_not_write() {
    let (head, hash) = STORED.rsplit_once('$').unwrap();
    let bad = [
        "".to_string(),
        "correct horse".to_string(),
        STORED.replace("pbkdf2-sha256", "pbkdf2-sha512"),
        STORED.replace("i=10000", "i=010000"),
        STORED.replace("i=10000", "i=+10000"),
        STORED.replace("i=10000", "i="),
        STORED.replace("i=10000", "i=9999"),
        STORED.replace("i=10000", "i=99999999999"),
        format!("{STORED}$"),
        format!("{head}${hash}="),
        format!("{head}${}", &hash[..hash.len() - 1]),
        STORED.replace("AAECAwQFBgcICQoLDA0ODw", "AAECAwQFBgcICQoLDA0O"),
        STORED.replace("AAECAwQFBgcICQoLDA0ODw", "AAECAwQFBgcICQoLDA0ODx"),
    ];
    for stored in &bad {
        assert_eq!(password::verify(b"correct horse", stored, 1_000_000), Err(Refused::Malformed), "{stored}");
    }
}

#[test]
fn a_stored_count_above_the_limit_is_refused_not_computed() {
    assert_eq!(password::verify(b"correct horse", STORED, 9_999), Err(Refused::Iterations));
    let huge = STORED.replace("i=10000", "i=4000000000");
    assert_eq!(password::verify(b"correct horse", &huge, 1_000_000), Err(Refused::Iterations));
}

#[test]
fn needs_rehash_when_the_count_is_below_the_wanted_one() {
    assert_eq!(password::needs_rehash(STORED, 10_000), Ok(false));
    assert_eq!(password::needs_rehash(STORED, 10_001), Ok(true));
    assert_eq!(password::needs_rehash("x", 10_001), Err(Refused::Malformed));
}

// ---- bearer ----

fn request(fields: &[(&str, &str)]) -> Request {
    Request {
        method: "GET".to_string(),
        path: "/".to_string(),
        query: None,
        version: (1, 1),
        headers: fields.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
    }
}

#[test]
fn a_bearer_token_is_read_in_any_case_of_the_scheme() {
    for (value, token) in [
        ("Bearer mF_9.B5f-4.1JqM", "mF_9.B5f-4.1JqM"),
        ("bearer abc", "abc"),
        ("BEARER   a+b/c~d==", "a+b/c~d=="),
    ] {
        assert_eq!(bearer::token(&request(&[("Host", "x"), ("authorization", value)])), Ok(token), "{value}");
    }
}

#[test]
fn anything_but_one_bearer_token_is_missing_or_malformed() {
    assert_eq!(bearer::token(&request(&[("Host", "x")])), Err(BearerRefused::Missing));
    let malformed = [
        "Basic dXNlcjpwYXNz",
        "Bearer",
        "Bearer ",
        "Bearer ==",
        "Bearer a=b",
        "Bearer a b",
        "Bearer a,b",
        "Bearer\ta",
        "Bearer \"a\"",
        "Bearerabc",
    ];
    for value in malformed {
        assert_eq!(bearer::token(&request(&[("Authorization", value)])), Err(BearerRefused::Malformed), "{value}");
    }
    let long = format!("Bearer {}", "a".repeat(8193));
    assert_eq!(bearer::token(&request(&[("Authorization", &long)])), Err(BearerRefused::Malformed));
    let two = request(&[("Authorization", "Bearer a"), ("AUTHORIZATION", "Bearer b")]);
    assert_eq!(bearer::token(&two), Err(BearerRefused::Malformed));
}

#[test]
fn the_challenge_names_the_realm_and_the_error_with_its_status() {
    let challenge = |r: &http::response::Response| {
        r.headers().iter().find(|(n, _)| n.eq_ignore_ascii_case("www-authenticate")).map(|(_, v)| v.clone())
    };
    let plain = bearer::unauthorized("api", None).unwrap();
    assert_eq!(plain.status, 401);
    assert_eq!(challenge(&plain).as_deref(), Some("Bearer realm=\"api\""));
    for (error, status, code) in [
        (Error::InvalidRequest, 400, "invalid_request"),
        (Error::InvalidToken, 401, "invalid_token"),
        (Error::InsufficientScope, 403, "insufficient_scope"),
    ] {
        let r = bearer::unauthorized("my api", Some(error)).unwrap();
        assert_eq!(r.status, status);
        assert_eq!(challenge(&r), Some(format!("Bearer realm=\"my api\", error=\"{code}\"")));
    }
    for realm in ["a\"b", "a\\b", "a\r\nX: y", "caf\u{e9}"] {
        assert!(bearer::unauthorized(realm, None).is_none(), "{realm:?}");
    }
}

// ---- token ----

const KEY_A: &[u8] = b"0123456789abcdef0123456789abcdef";
const KEY_B: &[u8] = b"fedcba9876543210fedcba9876543210";

fn keys(list: &[&[u8]]) -> Keys {
    Keys::new(list).unwrap()
}

/// A token with any header and claims, signed with `key`.
fn forge(key: &[u8], header: &str, claims: &str) -> String {
    let signed = format!("{}.{}", base64url::encode(header.as_bytes()), base64url::encode(claims.as_bytes()));
    format!("{signed}.{}", base64url::encode(&hmac_sha256(key, signed.as_bytes())))
}

#[test]
fn the_hs256_example_of_rfc_7515_verifies() {
    // RFC 7515, appendix A.1: the header and claims hold CR LF and spaces.
    let key = base64url::decode("AyM1SysPpbyDfgZld3umj1qzKObwVMkoqQ-EstJQLr_T-1qS0gZH75aKtMN3Yj0iPS4hcgUuTwjAzZr1Z9CAow").unwrap();
    let jws = "eyJ0eXAiOiJKV1QiLA0KICJhbGciOiJIUzI1NiJ9.\
               eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ.\
               dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let keys = keys(&[&key]);
    let claims = token::verify(&keys, jws, 1_300_000_000, &Policy::new()).unwrap();
    assert_eq!(claims.get("iss").and_then(Value::as_str), Some("joe"));
    assert_eq!(claims.get("http://example.com/is_root"), Some(&Value::Bool(true)));
    // exp is 1300819380; 30 s of leeway.
    assert!(token::verify(&keys, jws, 1_300_819_409, &Policy::new()).is_ok());
    assert_eq!(token::verify(&keys, jws, 1_300_819_410, &Policy::new()), Err(Failure::Expired));
}

#[test]
fn an_issued_token_carries_its_claims_iat_and_exp() {
    let keys = keys(&[KEY_A]);
    let jwt = token::issue(&keys, &[("sub", Value::String("42".into()))], 1000, 3600).unwrap();
    assert!(jwt.starts_with("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9."), "{jwt}");
    let claims = token::verify(&keys, &jwt, 1000, &Policy::new()).unwrap();
    assert_eq!(
        claims,
        Value::Object(vec![
            ("sub".into(), Value::String("42".into())),
            ("iat".into(), Value::Number(1000.0)),
            ("exp".into(), Value::Number(4600.0)),
        ].into())
    );
    let strict = Policy { leeway: 0, audience: None };
    assert!(token::verify(&keys, &jwt, 4599, &strict).is_ok());
    assert_eq!(token::verify(&keys, &jwt, 4600, &strict), Err(Failure::Expired));
}

#[test]
fn an_old_key_still_verifies_and_an_unknown_key_does_not() {
    let old = token::issue(&keys(&[KEY_B]), &[], 0, 60).unwrap();
    assert!(token::verify(&keys(&[KEY_A, KEY_B]), &old, 0, &Policy::new()).is_ok());
    assert_eq!(token::verify(&keys(&[KEY_A]), &old, 0, &Policy::new()), Err(Failure::Invalid));
    // A new token is signed with the first key only.
    let new = token::issue(&keys(&[KEY_A, KEY_B]), &[], 0, 60).unwrap();
    assert_eq!(token::verify(&keys(&[KEY_B]), &new, 0, &Policy::new()), Err(Failure::Invalid));
}

#[test]
fn changing_any_character_of_a_token_makes_it_invalid() {
    let keys = keys(&[KEY_A]);
    let jwt = token::issue(&keys, &[("sub", Value::String("u".into()))], 0, 60).unwrap();
    for i in 0..jwt.len() {
        let mut bytes = jwt.clone().into_bytes();
        bytes[i] = if bytes[i] == b'A' { b'B' } else { b'A' };
        let bad = String::from_utf8(bytes).unwrap();
        assert_eq!(token::verify(&keys, &bad, 0, &Policy::new()), Err(Failure::Invalid), "at {i}");
    }
}

#[test]
fn only_hs256_is_taken_even_with_a_good_mac() {
    let keys = keys(&[KEY_A]);
    let claims = r#"{"sub":"u"}"#;
    assert!(token::verify(&keys, &forge(KEY_A, r#"{"alg":"HS256"}"#, claims), 0, &Policy::new()).is_ok());
    assert!(token::verify(&keys, &forge(KEY_A, r#"{"alg":"HS256","typ":"jwt"}"#, claims), 0, &Policy::new()).is_ok());
    for header in [
        r#"{"alg":"none"}"#,
        r#"{"alg":"HS512"}"#,
        r#"{"alg":"hs256"}"#,
        r#"{"typ":"JWT"}"#,
        r#"{"alg":"HS256","typ":"JOSE+JSON"}"#,
        r#"{"alg":"HS256","crit":["exp"]}"#,
        r#"["HS256"]"#,
        "not json",
    ] {
        assert_eq!(token::verify(&keys, &forge(KEY_A, header, claims), 0, &Policy::new()), Err(Failure::Invalid), "{header}");
    }
    // An unsigned token in the form of RFC 7519, section 6.1.
    let unsigned = format!("{}.{}.", base64url::encode(br#"{"alg":"none"}"#), base64url::encode(claims.as_bytes()));
    assert_eq!(token::verify(&keys, &unsigned, 0, &Policy::new()), Err(Failure::Invalid));
}

#[test]
fn expired_is_told_only_when_the_signature_is_good() {
    let expired = forge(KEY_B, r#"{"alg":"HS256"}"#, r#"{"exp":10}"#);
    assert_eq!(token::verify(&keys(&[KEY_B]), &expired, 100, &Policy::new()), Err(Failure::Expired));
    assert_eq!(token::verify(&keys(&[KEY_A]), &expired, 100, &Policy::new()), Err(Failure::Invalid));
}

#[test]
fn claims_are_objects_and_times_are_whole_seconds() {
    let keys = keys(&[KEY_A]);
    let header = r#"{"alg":"HS256"}"#;
    for claims in [r#"[1]"#, r#""s""#, r#"{"exp":1.5}"#, r#"{"exp":-1}"#, r#"{"exp":"9"}"#, r#"{"nbf":null}"#, r#"{"exp":9007199254740992}"#] {
        assert_eq!(token::verify(&keys, &forge(KEY_A, header, claims), 0, &Policy::new()), Err(Failure::Invalid), "{claims}");
    }
    assert!(token::verify(&keys, &forge(KEY_A, header, r#"{"exp":9007199254740991}"#), 0, &Policy::new()).is_ok());
}

#[test]
fn not_before_waits_for_the_leeway() {
    let keys = keys(&[KEY_A]);
    let jwt = forge(KEY_A, r#"{"alg":"HS256"}"#, r#"{"nbf":1000}"#);
    assert_eq!(token::verify(&keys, &jwt, 969, &Policy::new()), Err(Failure::Invalid));
    assert!(token::verify(&keys, &jwt, 970, &Policy::new()).is_ok());
    let strict = Policy { leeway: 0, audience: None };
    assert_eq!(token::verify(&keys, &jwt, 999, &strict), Err(Failure::Invalid));
    assert!(token::verify(&keys, &jwt, 1000, &strict).is_ok());
}

#[test]
fn a_named_audience_must_be_in_aud() {
    let keys = keys(&[KEY_A]);
    let header = r#"{"alg":"HS256"}"#;
    let want = Policy { leeway: 30, audience: Some("api") };
    assert!(token::verify(&keys, &forge(KEY_A, header, r#"{"aud":"api"}"#), 0, &want).is_ok());
    assert!(token::verify(&keys, &forge(KEY_A, header, r#"{"aud":["web","api"]}"#), 0, &want).is_ok());
    for claims in [r#"{}"#, r#"{"aud":"web"}"#, r#"{"aud":["web"]}"#, r#"{"aud":"API"}"#] {
        assert_eq!(token::verify(&keys, &forge(KEY_A, header, claims), 0, &want), Err(Failure::Invalid), "{claims}");
    }
    // With no audience named, aud is not looked at.
    assert!(token::verify(&keys, &forge(KEY_A, header, r#"{"aud":"web"}"#), 0, &Policy::new()).is_ok());
}

#[test]
fn every_token_issue_gives_is_one_verify_and_bearer_take() {
    let keys = keys(&[KEY_A]);
    let (mut fitted, mut refused) = (0, 0);
    // Claims around the size where the token reaches MAX_TOKEN bytes.
    for n in 6_000..6_100 {
        match token::issue(&keys, &[("data", Value::String("x".repeat(n)))], 0, 60) {
            Ok(jwt) => {
                fitted += 1;
                assert!(jwt.len() <= token::MAX_TOKEN, "{n}: {} bytes", jwt.len());
                assert!(token::verify(&keys, &jwt, 0, &Policy::new()).is_ok(), "{n}: {} bytes", jwt.len());
                let value = format!("Bearer {jwt}");
                assert_eq!(bearer::token(&request(&[("Host", "x"), ("Authorization", &value)])), Ok(jwt.as_str()), "{n}");
            }
            Err(e) => {
                refused += 1;
                assert_eq!(e, IssueError::TooLong, "{n}");
            }
        }
    }
    assert!(fitted > 0 && refused > 0, "the sizes tried must straddle the limit: {fitted} fitted, {refused} refused");
}

#[test]
fn issue_refuses_its_own_claims_twice_names_and_times_past_the_limit() {
    let keys = keys(&[KEY_A]);
    assert_eq!(token::issue(&keys, &[("exp", Value::Null)], 0, 1), Err(IssueError::Claim));
    assert_eq!(token::issue(&keys, &[("iat", Value::Null)], 0, 1), Err(IssueError::Claim));
    assert_eq!(token::issue(&keys, &[("a", Value::Null), ("a", Value::Null)], 0, 1), Err(IssueError::Claim));
    assert_eq!(token::issue(&keys, &[], token::MAX_TIME, 1), Err(IssueError::Time));
    assert_eq!(token::issue(&keys, &[], u64::MAX, 1), Err(IssueError::Time));
    assert!(token::issue(&keys, &[], token::MAX_TIME - 1, 1).is_ok());
}

#[test]
fn keys_are_long_enough_few_enough_and_never_printed() {
    assert_eq!(Keys::new(&[]).unwrap_err(), KeyError::Count);
    assert_eq!(Keys::new(&[KEY_A; 9]).unwrap_err(), KeyError::Count);
    assert_eq!(Keys::new(&[KEY_A, &KEY_B[..31]]).unwrap_err(), KeyError::TooShort(1));
    let printed = format!("{:?}", keys(&[KEY_A]));
    assert_eq!(printed, "Keys(1 keys, hidden)");
    assert!(!printed.contains("0123"));
}

#[test]
fn a_token_longer_than_the_limit_or_without_three_parts_is_invalid() {
    let keys = keys(&[KEY_A]);
    let long = forge(KEY_A, r#"{"alg":"HS256"}"#, &format!(r#"{{"pad":"{}"}}"#, "x".repeat(7000)));
    assert!(long.len() > token::MAX_TOKEN);
    assert_eq!(token::verify(&keys, &long, 0, &Policy::new()), Err(Failure::Invalid));
    let good = forge(KEY_A, r#"{"alg":"HS256"}"#, "{}");
    for bad in [String::new(), good.replace('.', ""), format!("{good}."), format!("{good}.x")] {
        assert_eq!(token::verify(&keys, &bad, 0, &Policy::new()), Err(Failure::Invalid), "{bad}");
    }
}

// ---- base32 ----

#[test]
fn base32_writes_the_vectors_of_rfc_4648_without_padding() {
    // RFC 4648 section 10, with the "=" taken off.
    for (bytes, text) in [
        (&b""[..], ""),
        (b"f", "MY"),
        (b"fo", "MZXQ"),
        (b"foo", "MZXW6"),
        (b"foob", "MZXW6YQ"),
        (b"fooba", "MZXW6YTB"),
        (b"foobar", "MZXW6YTBOI"),
    ] {
        assert_eq!(base32::encode(bytes), text, "{bytes:?}");
        assert_eq!(base32::decode(text).as_deref(), Ok(bytes), "{text}");
        assert_eq!(base32::encoded_len(bytes.len()), text.len());
    }
}

#[test]
fn base32_of_every_length_reads_back_in_either_case() {
    for n in 0..=45usize {
        let bytes: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
        let text = base32::encode(&bytes);
        assert_eq!(text.len(), base32::encoded_len(n));
        assert_eq!(base32::decode(&text).as_deref(), Ok(&bytes[..]), "{n} bytes");
        assert_eq!(base32::decode(&text.to_ascii_lowercase()).as_deref(), Ok(&bytes[..]), "{n} bytes, small letters");
    }
    // The seed of RFC 4226, which apps show as this text.
    assert_eq!(base32::encode(b"12345678901234567890"), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
}

#[test]
fn base32_reads_only_what_encode_writes() {
    for bad in [
        "MY======", // padding
        "MZXW6YQ=",
        "MY ", // white space
        " MY",
        "MZ XQ",
        "M-Y",
        "MY\n",
        "0Y", "1Y", "8Y", "9Y", // digits that are not in the alphabet
        "M\u{c4}", // not ASCII
        "M",       // one character carries 5 bits: no byte
        "MZX",     // three characters carry 15 bits
        "MZXW6Y",  // six carry 30
        "MZ",      // the unused bits are not zero: "MY" is the one byte
        "MZXW6YR", // the same, at the end of a longer text
        "MZXW6YTBOJ", // and with six bytes
        "A", "AAA", "AAAAAA", // zero bits, but still no whole byte
    ] {
        assert_eq!(base32::decode(bad), Err(base32::NotCanonical), "{bad:?}");
    }
}

// ---- hotp ----

/// RFC 4226 appendix D: the secret of the test, and the 6-digit codes of counters 0 to 9.
const HOTP_SECRET: &[u8] = b"12345678901234567890";
const HOTP_CODES: [&str; 10] = ["755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583", "399871", "520489"];

#[test]
fn hotp_gives_the_values_of_rfc_4226_appendix_d() {
    for (counter, want) in HOTP_CODES.iter().enumerate() {
        assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, counter as u64, 6).as_deref(), Ok(*want), "counter {counter}");
    }
}

#[test]
fn hotp_of_more_digits_is_the_same_number_with_more_of_it() {
    // From Python: the 31-bit numbers of appendix D (1284755224, 1094287082, ...) modulo 10^7 and 10^8.
    let seven = ["4755224", "4287082", "7359152", "6969429", "0338314", "8254676", "8287922", "2162583", "3399871", "5520489"];
    let eight = ["84755224", "94287082", "37359152", "26969429", "40338314", "68254676", "18287922", "82162583", "73399871", "45520489"];
    for counter in 0..10u64 {
        assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, counter, 7).as_deref(), Ok(seven[counter as usize]));
        assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, counter, 8).as_deref(), Ok(eight[counter as usize]));
    }
}

#[test]
fn a_code_keeps_its_leading_zeros() {
    // RFC 6238 appendix B, time 1111111109 (step 37037036): 8 digits 07081804, so 6 are 081804.
    assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, 37037036, 6).as_deref(), Ok("081804"));
    assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, 37037036, 8).as_deref(), Ok("07081804"));
    // Appendix D, counter 4, with 7 digits.
    assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, 4, 7).as_deref(), Ok("0338314"));
}

#[test]
fn the_counter_is_eight_bytes_big_endian() {
    // From Python: hmac.new(secret, struct.pack(">Q", n), "sha1"), cut as RFC 4226 says, 8 digits.
    assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, (1 << 32) + 1, 8).as_deref(), Ok("39108930"));
    assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, u64::MAX, 8).as_deref(), Ok("63094451"));
}

#[test]
fn hotp_refuses_a_short_or_long_secret_and_digits_outside_6_to_8() {
    for len in [0, 1, 15] {
        assert_eq!(otp::hotp(Algorithm::Sha1, &vec![7u8; len], 0, 6), Err(otp::Refused::Secret), "{len} bytes");
    }
    assert!(otp::hotp(Algorithm::Sha1, &[7u8; 16], 0, 6).is_ok());
    assert!(otp::hotp(Algorithm::Sha1, &[7u8; otp::MAX_SECRET], 0, 6).is_ok());
    assert_eq!(otp::hotp(Algorithm::Sha1, &[7u8; otp::MAX_SECRET + 1], 0, 6), Err(otp::Refused::Secret));
    for digits in [0, 1, 5, 9, 10, 100, u32::MAX] {
        assert_eq!(otp::hotp(Algorithm::Sha1, HOTP_SECRET, 0, digits), Err(otp::Refused::Digits), "{digits} digits");
    }
}

#[test]
fn hotp_verify_looks_ahead_and_says_which_counter() {
    let ok = |given: &str, counter, ahead| otp::hotp_verify(Algorithm::Sha1, HOTP_SECRET, given, 6, counter, ahead);
    assert_eq!(ok("755224", 0, 0), Ok(Some(0)));
    assert_eq!(ok("359152", 0, 0), Ok(None));
    assert_eq!(ok("359152", 0, 2), Ok(Some(2)));
    assert_eq!(ok("359152", 0, 1), Ok(None));
    assert_eq!(ok("359152", 2, 0), Ok(Some(2)));
    // Behind the counter is not looked at: that code was used.
    assert_eq!(ok("755224", 1, 5), Ok(None));
    assert_eq!(ok("755224", 0, otp::MAX_LOOK_AHEAD + 1), Err(otp::Refused::Window));
    assert_eq!(ok("000000", u64::MAX, otp::MAX_LOOK_AHEAD), Ok(None));
    assert_eq!(otp::hotp_verify(Algorithm::Sha1, &[0u8; 15], "755224", 6, 0, 0), Err(otp::Refused::Secret));
    assert_eq!(otp::hotp_verify(Algorithm::Sha1, HOTP_SECRET, "755224", 5, 0, 0), Err(otp::Refused::Digits));
}

// ---- totp ----

/// RFC 6238 appendix B. The seed is the ASCII digits "1234567890" repeated to 20 bytes for SHA-1,
/// 32 for SHA-256 and 64 for SHA-512: each hash has a seed as long as its own output.
const SEED_SHA1: &[u8] = b"12345678901234567890";
const SEED_SHA256: &[u8] = b"12345678901234567890123456789012";
const SEED_SHA512: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";
/// (time, SHA-1, SHA-256, SHA-512), 8 digits, a step of 30 seconds.
const TOTP_VECTORS: [(u64, &str, &str, &str); 6] = [
    (59, "94287082", "46119246", "90693936"),
    (1111111109, "07081804", "68084774", "25091201"),
    (1111111111, "14050471", "67062674", "99943326"),
    (1234567890, "89005924", "91819424", "93441116"),
    (2000000000, "69279037", "90698825", "38618901"),
    (20000000000, "65353130", "77737706", "47863826"),
];

#[test]
fn totp_gives_the_values_of_rfc_6238_appendix_b_for_the_three_hashes() {
    for (time, sha1, sha256, sha512) in TOTP_VECTORS {
        for (algorithm, seed, want) in [
            (Algorithm::Sha1, SEED_SHA1, sha1),
            (Algorithm::Sha256, SEED_SHA256, sha256),
            (Algorithm::Sha512, SEED_SHA512, sha512),
        ] {
            let totp = Totp::new(algorithm, 8, 30).unwrap();
            assert_eq!(totp.code(seed, time).as_deref(), Ok(want), "{algorithm:?} at {time}");
            assert_eq!(totp.verify(seed, want, time, 0, None), Ok(Some(time / 30)), "{algorithm:?} at {time}");
        }
    }
}

#[test]
fn a_step_is_the_whole_periods_since_1970() {
    let totp = Totp::default();
    assert_eq!((totp.algorithm(), totp.digits(), totp.period()), (Algorithm::Sha1, 6, 30));
    assert_eq!([totp.step(0), totp.step(29), totp.step(30), totp.step(59), totp.step(60)], [0, 0, 1, 1, 2]);
    let minute = Totp::new(Algorithm::Sha1, 6, 60).unwrap();
    assert_eq!([minute.step(59), minute.step(60), minute.step(119)], [0, 1, 1]);
    // A step of 60 seconds is not one of 30: the same time has another counter, so another code.
    assert_eq!(minute.code(SEED_SHA1, 1111111109), otp::hotp(Algorithm::Sha1, SEED_SHA1, 18518518, 6));
    assert_ne!(minute.code(SEED_SHA1, 1111111109), totp.code(SEED_SHA1, 1111111109));
    // The largest time does not overflow.
    assert_eq!(Totp::new(Algorithm::Sha1, 6, 1).unwrap().step(u64::MAX), u64::MAX);
}

#[test]
fn totp_refuses_digits_and_periods_it_cannot_use() {
    for digits in [0, 5, 9] {
        assert_eq!(Totp::new(Algorithm::Sha1, digits, 30), Err(otp::Refused::Digits));
    }
    for period in [0, otp::MAX_PERIOD + 1, u64::MAX] {
        assert_eq!(Totp::new(Algorithm::Sha1, 6, period), Err(otp::Refused::Period), "{period}");
    }
    assert!(Totp::new(Algorithm::Sha1, 6, 1).is_ok());
    assert!(Totp::new(Algorithm::Sha1, 6, otp::MAX_PERIOD).is_ok());
}

/// The 6-digit SHA-1 codes of the steps around 37037036 (time 1111111109), from Python.
const AROUND: [(u64, &str); 7] = [
    (37037033, "404137"),
    (37037034, "150727"),
    (37037035, "731029"),
    (37037036, "081804"),
    (37037037, "050471"),
    (37037038, "266759"),
    (37037039, "306183"),
];

#[test]
fn a_code_is_taken_in_the_window_and_the_step_that_matched_is_told() {
    let totp = Totp::default();
    let now = 1111111109;
    let at = |code: &str, window| totp.verify(SEED_SHA1, code, now, window, None);
    // The default of one step either side takes the step before, this one and the next.
    assert_eq!(at("731029", otp::DEFAULT_WINDOW), Ok(Some(37037035)));
    assert_eq!(at("081804", otp::DEFAULT_WINDOW), Ok(Some(37037036)));
    assert_eq!(at("050471", otp::DEFAULT_WINDOW), Ok(Some(37037037)));
    // Two steps away is outside it, on both sides.
    assert_eq!(at("150727", otp::DEFAULT_WINDOW), Ok(None));
    assert_eq!(at("266759", otp::DEFAULT_WINDOW), Ok(None));
    assert_eq!(at("404137", otp::DEFAULT_WINDOW), Ok(None));
    assert_eq!(at("306183", otp::DEFAULT_WINDOW), Ok(None));
    // A window of 0 is this step alone, and of 2 reaches two either side but not three.
    assert_eq!(at("081804", 0), Ok(Some(37037036)));
    assert_eq!(at("731029", 0), Ok(None));
    assert_eq!(at("050471", 0), Ok(None));
    assert_eq!(at("150727", 2), Ok(Some(37037034)));
    assert_eq!(at("266759", 2), Ok(Some(37037038)));
    assert_eq!(at("404137", 2), Ok(None));
    assert_eq!(at("306183", 2), Ok(None));
    for (step, code) in AROUND {
        let want = if step.abs_diff(37037036) <= 3 { Some(step) } else { None };
        assert_eq!(at(code, 3), Ok(want), "step {step}");
    }
    // The first and the last second of the step make no difference.
    for time in [1111111080, 1111111109] {
        assert_eq!(totp.verify(SEED_SHA1, "081804", time, 0, None), Ok(Some(37037036)), "time {time}");
    }
    assert_eq!(totp.verify(SEED_SHA1, "081804", 1111111110, 0, None), Ok(None));
}

#[test]
fn the_window_stops_at_the_start_of_time_and_at_its_end() {
    let totp = Totp::default();
    // Step 0 has no step before it: nothing wraps round to the largest number.
    let code0 = totp.code(SEED_SHA1, 0).unwrap();
    assert_eq!(code0, "755224");
    assert_eq!(totp.verify(SEED_SHA1, &code0, 0, 1, None), Ok(Some(0)));
    assert_eq!(totp.verify(SEED_SHA1, &code0, 29, 3, None), Ok(Some(0)));
    let wrapped = otp::hotp(Algorithm::Sha1, SEED_SHA1, u64::MAX, 6).unwrap();
    assert_eq!(totp.verify(SEED_SHA1, &wrapped, 0, 10, None), Ok(None));
    // The same at the other end, with a step of one second.
    let second = Totp::new(Algorithm::Sha1, 6, 1).unwrap();
    assert_eq!(second.verify(SEED_SHA1, &wrapped, u64::MAX, 1, None), Ok(Some(u64::MAX)));
    assert_eq!(second.verify(SEED_SHA1, &code0, u64::MAX, 10, None), Ok(None));
}

#[test]
fn a_step_that_was_used_is_not_taken_again() {
    let totp = Totp::default();
    let now = 1111111109;
    let used = totp.verify(SEED_SHA1, "081804", now, 1, None).unwrap();
    assert_eq!(used, Some(37037036));
    // The caller stores the step. The same code is now refused, and so is an earlier one.
    assert_eq!(totp.verify(SEED_SHA1, "081804", now, 1, used), Ok(None));
    assert_eq!(totp.verify(SEED_SHA1, "731029", now, 1, used), Ok(None));
    // The next step's code is still good.
    assert_eq!(totp.verify(SEED_SHA1, "050471", now, 1, used), Ok(Some(37037037)));
    // A code is refused when its step is the stored one, and taken when the stored one is before it.
    assert_eq!(totp.verify(SEED_SHA1, "731029", now, 1, Some(37037034)), Ok(Some(37037035)));
    assert_eq!(totp.verify(SEED_SHA1, "731029", now, 1, Some(37037035)), Ok(None));
    // A stored step at the end of the numbers refuses everything, and does not wrap.
    assert_eq!(totp.verify(SEED_SHA1, "081804", now, 10, Some(u64::MAX)), Ok(None));
    assert_eq!(totp.verify(SEED_SHA1, "081804", now, 10, Some(u64::MAX - 1)), Ok(None));
}

#[test]
fn a_code_that_differs_in_any_digit_is_refused() {
    // The compare is over all digits: a wrong digit anywhere, whichever it is, is a wrong code.
    for digits in [6, 7, 8] {
        let totp = Totp::new(Algorithm::Sha1, digits, 30).unwrap();
        let good = totp.code(SEED_SHA1, 1111111109).unwrap();
        assert_eq!(totp.verify(SEED_SHA1, &good, 1111111109, 0, None), Ok(Some(37037036)));
        for at in 0..digits as usize {
            for other in b'0'..=b'9' {
                if other == good.as_bytes()[at] {
                    continue;
                }
                let mut bad = good.clone().into_bytes();
                bad[at] = other;
                let bad = String::from_utf8(bad).unwrap();
                // The window is 0, so no neighbor's code can match it by chance.
                assert_eq!(totp.verify(SEED_SHA1, &bad, 1111111109, 0, None), Ok(None), "{bad} for {good}");
            }
        }
    }
}

#[test]
fn a_code_of_the_wrong_length_or_of_other_characters_is_just_wrong() {
    let totp = Totp::default();
    for given in [
        "", "0", "08180", "0818040", "08180400", "081804 ", " 081804", "08 1804", "08-1804", "08180\u{0}",
        "08180a", "0x1804", "\u{660}\u{668}\u{661}\u{668}\u{660}\u{664}", "\u{ff10}\u{ff18}\u{ff11}\u{ff18}\u{ff10}\u{ff14}",
        "08180\u{ff14}", "\n", "081804\n", "+81804", "-81804", "08180\u{e9}", "\u{10ffff}",
        "99999999999999999999999999999999999999999999999999999999999999999999999999999999",
    ] {
        assert_eq!(totp.verify(SEED_SHA1, given, 1111111109, 1, None), Ok(None), "{given:?}");
        assert_eq!(otp::hotp_verify(Algorithm::Sha1, SEED_SHA1, given, 6, 0, 3), Ok(None), "{given:?}");
    }
    // Eight digits asked for: a code of six is wrong.
    let eight = Totp::new(Algorithm::Sha1, 8, 30).unwrap();
    assert_eq!(eight.verify(SEED_SHA1, "081804", 1111111109, 1, None), Ok(None));
    assert_eq!(eight.verify(SEED_SHA1, "07081804", 1111111109, 1, None), Ok(Some(37037036)));
}

#[test]
fn verify_refuses_a_short_secret_and_a_wide_window() {
    let totp = Totp::default();
    assert_eq!(totp.verify(&[1u8; 15], "081804", 0, 1, None), Err(otp::Refused::Secret));
    assert_eq!(totp.verify(&[], "081804", 0, 1, None), Err(otp::Refused::Secret));
    assert_eq!(totp.verify(&[1u8; 16], "081804", 0, 1, None), Ok(None));
    assert_eq!(totp.verify(SEED_SHA1, "081804", 0, otp::MAX_WINDOW + 1, None), Err(otp::Refused::Window));
    assert_eq!(totp.verify(SEED_SHA1, "081804", 0, u64::MAX, None), Err(otp::Refused::Window));
    assert_eq!(totp.verify(SEED_SHA1, "081804", 0, otp::MAX_WINDOW, None), Ok(None));
    assert_eq!(totp.code(&[1u8; 15], 0), Err(otp::Refused::Secret));
}

// ---- secrets and the link ----

#[test]
fn a_secret_is_from_the_random_source_and_at_least_128_bits() {
    for len in [0, 1, 15, otp::MAX_SECRET + 1, usize::MAX] {
        assert_eq!(otp::generate_secret(len), Err(otp::Refused::Secret), "{len}");
    }
    let a = otp::generate_secret(otp::RECOMMENDED_SECRET).unwrap();
    let b = otp::generate_secret(otp::RECOMMENDED_SECRET).unwrap();
    assert_eq!((a.len(), b.len()), (20, 20));
    assert_ne!(a, b);
    assert_ne!(a, vec![0u8; 20]);
    assert_eq!(otp::generate_secret(otp::MIN_SECRET).unwrap().len(), 16);
    assert_eq!(otp::generate_secret(otp::MAX_SECRET).unwrap().len(), 128);
    // What it makes, the app reads: base32 and back, and a code can be made with it.
    assert_eq!(base32::decode(&base32::encode(&a)).as_deref(), Ok(&a[..]));
    assert!(Totp::default().code(&a, 0).is_ok());
}

#[test]
fn the_link_for_a_known_example() {
    let totp = Totp::default();
    assert_eq!(
        otp::uri("Example", "alice@example.com", SEED_SHA1, &totp).as_deref(),
        Ok("otpauth://totp/Example:alice%40example.com?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=Example&algorithm=SHA1&digits=6&period=30") // not-a-secret: the test seed of RFC 6238
    );
    let strong = Totp::new(Algorithm::Sha512, 8, 60).unwrap();
    let link = otp::uri("Example", "alice@example.com", SEED_SHA512, &strong).unwrap();
    let want = format!(
        "otpauth://totp/Example:alice%40example.com?secret={}&issuer=Example&algorithm=SHA512&digits=8&period=60",
        base32::encode(SEED_SHA512)
    );
    assert_eq!(link, want);
    let sha256 = Totp::new(Algorithm::Sha256, 7, 45).unwrap();
    let link = otp::uri("Example", "bob", SEED_SHA256, &sha256).unwrap();
    assert!(link.ends_with("&algorithm=SHA256&digits=7&period=45"), "{link}");
}

#[test]
fn the_link_encodes_the_issuer_and_the_account_and_keeps_to_its_parts() {
    let link = otp::uri("A&B Corp #1?", "j\u{e9} d\u{f6}e+x/y%z", SEED_SHA1, &Totp::default()).unwrap();
    // Space is %20, never +; a letter outside ASCII is the percent-encoding of its UTF-8 bytes.
    assert_eq!(
        link,
        "otpauth://totp/A%26B%20Corp%20%231%3F:j%C3%A9%20d%C3%B6e%2Bx%2Fy%25z?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=A%26B%20Corp%20%231%3F&algorithm=SHA1&digits=6&period=30" // not-a-secret: the test seed of RFC 6238
    );
    // One "?" and four "&", whatever the names hold.
    assert_eq!(link.matches('?').count(), 1);
    assert_eq!(link.matches('&').count(), 4);
    // The unreserved characters are not encoded.
    assert!(otp::uri("a-b.c_d~E9", "x", SEED_SHA1, &Totp::default()).unwrap().starts_with("otpauth://totp/a-b.c_d~E9:x?"));
}

#[test]
fn the_link_refuses_a_bad_secret_or_label() {
    let totp = Totp::default();
    assert_eq!(otp::uri("Example", "a", &SEED_SHA1[..15], &totp), Err(otp::Refused::Secret));
    for (issuer, account) in [("", "a"), ("Example", ""), ("Exa:mple", "a"), ("Example", "a:b"), (":", ":")] {
        assert_eq!(otp::uri(issuer, account, SEED_SHA1, &totp), Err(otp::Refused::Label), "{issuer:?} {account:?}");
    }
    let long = "x".repeat(otp::MAX_LABEL + 1);
    assert_eq!(otp::uri(&long, "a", SEED_SHA1, &totp), Err(otp::Refused::Label));
    assert_eq!(otp::uri("a", &long, SEED_SHA1, &totp), Err(otp::Refused::Label));
    assert!(otp::uri(&"x".repeat(otp::MAX_LABEL), "a", SEED_SHA1, &totp).is_ok());
}

#[test]
fn no_part_of_the_auth_code_can_panic_by_construction() {
    // A program built with Rattle aborts on a panic, so reading a token or a password field that a client sent must not have a way to one.
    for (file, source) in [
        ("base32.rs", include_str!("base32.rs")),
        ("bearer.rs", include_str!("bearer.rs")),
        ("cbor.rs", include_str!("cbor.rs")),
        ("discovery.rs", include_str!("discovery.rs")),
        ("id_token.rs", include_str!("id_token.rs")),
        ("jwk.rs", include_str!("jwk.rs")),
        ("lib.rs", include_str!("lib.rs")),
        ("oauth.rs", include_str!("oauth.rs")),
        ("otp.rs", include_str!("otp.rs")),
        ("passkey.rs", include_str!("passkey.rs")),
        ("password.rs", include_str!("password.rs")),
        ("providers.rs", include_str!("providers.rs")),
        ("recovery.rs", include_str!("recovery.rs")),
        ("token.rs", include_str!("token.rs")),
    ] {
        let found = no_panic::sites(source);
        assert!(found.is_empty(), "{file} can panic here: {found:?}");
    }
}
