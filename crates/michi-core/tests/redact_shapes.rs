//! Reproductions of the audit's redaction probes (security #2) plus the idempotence property. Each probe leaked a
//! secret before the net was widened.

use michi_core::redact::{redact_common_shapes, redact_url_userinfo, REDACTED};
use michi_core::{DomainError, ErrorCode};
use proptest::prelude::*;

#[test]
fn a_json_escaped_url_is_redacted() {
    let out = redact_url_userinfo(r#"{"url":"https:\/\/bot:ghp_SECRET@github.com\/o\/r"}"#);
    assert!(!out.contains("ghp_SECRET"), "{out}");
    assert!(out.contains("github.com"), "the host is kept: {out}");
}

#[test]
fn a_quote_inside_the_password_does_not_hide_it() {
    let out = redact_url_userinfo(r#"postgres://u:p"w@host/db"#);
    assert_eq!(out, format!("postgres://{REDACTED}@host/db"));
}

#[test]
fn a_json_escaped_quote_inside_the_password_does_not_hide_it() {
    let out = redact_url_userinfo(r#"{"url":"postgres://user:p\"w@host/db"}"#);
    assert_eq!(out, format!(r#"{{"url":"postgres://{REDACTED}@host/db"}}"#));
    assert!(!out.contains("user") && !out.contains(r#"p\"w"#), "{out}");
    // A JSON-escaped URL without userinfo still does not swallow a later email field.
    let clean = r#"{\"url\":\"https:\/\/host\",\"b\":\"me@example.com\"}"#;
    assert_eq!(redact_url_userinfo(clean), clean);
}

#[test]
fn a_quote_after_a_url_without_userinfo_does_not_eat_the_next_field() {
    let s = r#"{"a":"https://host/x","b":"me@example.com"}"#;
    assert_eq!(redact_url_userinfo(s), s);
}

#[test]
fn a_percent_encoded_url_is_redacted() {
    for sep in ["https%3A%2F%2F", "https%3a%2f%2f"] {
        let out = redact_url_userinfo(&format!("{sep}bot%3Aghp_SECRET%40github.com"));
        assert!(!out.contains("ghp_SECRET"), "{out}");
        assert!(out.contains("github.com"), "{out}");
    }
}

#[test]
fn query_string_secrets_are_redacted() {
    for key in ["token", "access_token", "api_key", "apikey", "X-Api-Key", "client_secret", "password", "sig", "auth"] {
        let text = format!("error sending request for url (https://api.x.com/v1?a=1&{key}=SECRETVALUE&b=2)");
        let out = redact_common_shapes(&text);
        assert!(!out.contains("SECRETVALUE"), "{key}: {out}");
        assert!(out.contains("a=1") && out.contains("b=2"), "other params are kept: {out}");
    }
}

#[test]
fn harmless_query_keys_are_kept() {
    let s = "https://api.x.com/v1?page=2&limit=10&status_code=500&monkey=banana";
    assert_eq!(redact_common_shapes(s), s);
}

#[test]
fn well_known_token_shapes_are_redacted() {
    let tail = "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6";
    for token in [
        format!("npm_{tail}"),
        format!("ghp_{tail}"),
        format!("github_pat_{tail}"),
        format!("pypi-{tail}"),
        format!("Bearer {tail}"),
        format!("BEARER {tail}"),
        format!("BeArEr {tail}"),
        format!("Bearer   {tail}"),
        format!("Bearer\t{tail}"),
        format!("BEARER\t  {tail}"),
    ] {
        let out = redact_common_shapes(&format!("publish failed: {token} was refused"));
        assert!(!out.contains(tail), "{token}: {out}");
        assert!(out.contains("publish failed") && out.contains("was refused"), "{out}");
    }
    assert_eq!(redact_common_shapes(&format!("BEARER\t  {tail}")), format!("BEARER\t  {REDACTED}"));
}

#[test]
fn short_lookalikes_are_kept() {
    let s = "pypi-mirror is down; Bearer authentication failed; npm_config unset";
    assert_eq!(redact_common_shapes(s), s);
}

#[test]
fn from_error_redacts_a_query_token_in_the_top_level_display() {
    let req = std::io::Error::other("request failed: https://api.x.com/?token=ghp_SECRET");
    let e = DomainError::from_error(ErrorCode::ExternalFailure, &req);
    assert!(
        !e.render(michi_core::OutputFormat::Text).contains("ghp_SECRET"),
        "{}",
        e.render(michi_core::OutputFormat::Text)
    );
}

/// Shapes that leaked in review or that a hostile corpus produced: each carries `SECRETVALUE` and none may keep it.
const HOSTILE: &[&str] = &[
    // Scheme words: the credential after the scheme is the secret.
    "authorization=Basic SECRETVALUE",
    "Authorization: Basic SECRETVALUE",
    "Authorization: Basic 'SECRETVALUE'",
    "authorization: bearer SECRETVALUE",
    "Authorization: Bearer \"SECRETVALUE\"",
    r#"Authorization: Bearer \"SECRETVALUE\""#,
    "Proxy-Authorization: Token SECRETVALUE",
    "auth=Digest SECRETVALUE",
    "Authorization:   Basic   SECRETVALUE and more",
    // Case-insensitive and multi-whitespace Bearer tokens.
    "BEARER SECRETVALUE1234567",
    "BeArEr\t  SECRETVALUE1234567",
    // Quoted values, escaped quotes inside.
    "token=\"SECRETVALUE\"",
    "token='SECRETVALUE'",
    "password=\"SEC\\\"RETVALUE\"",
    "api_key = \"SECRETVALUE\" next",
    // JSON, plain and escaped (including JSON-in-JSON escaped quotes).
    r#"{"password": "SECRETVALUE"}"#,
    r#"{"a":1,"client_secret":"SECRETVALUE","b":2}"#,
    r#"{\"token\":\"SECRETVALUE\"}"#,
    r#"{\"password\":\"pre\\\"SECRETVALUE\"}"#,
    r#"{"token":SECRETVALUE}"#,
    // Form bodies and query strings.
    "a=1&token=SECRETVALUE&b=2",
    "a=1&TOKEN=SECRETVALUE",
    "x=1&Access-Token=SECRETVALUE",
    // Headers.
    "Cookie: sid=SECRETVALUE; theme=dark",
    "Set-Cookie: session=SECRETVALUE; Path=/; HttpOnly",
    "X-Api-Key: SECRETVALUE",
    "x-api-key:SECRETVALUE",
    "GET / HTTP/1.1\nHost: h\nAuthorization: Bearer SECRETVALUE\nAccept: */*",
    // URLs inside quotes (including JSON-escaped quotes inside the password).
    r#"{"url":"https://bot:SECRETVALUE@host/x"}"#,
    r#"{"url":"postgres://u:p\"SECRETVALUE@host/db"}"#,
    "see 'postgres://u:SECRETVALUE@db/x' now",
    // Unicode lookalike separators.
    "token\u{FF1D}SECRETVALUE",
    "password\u{FF1A} SECRETVALUE",
    // Very long neighbours.
    "{LONG}token=SECRETVALUE{LONG}",
];

#[test]
fn the_hostile_corpus_does_not_leak_and_is_stable() {
    let long = "a=b&".repeat(5_000);
    for case in HOSTILE {
        let text = case.replace("{LONG}", &long);
        let out = redact_common_shapes(&text);
        assert!(!out.contains("SECRETVALUE"), "leaked: {case:?} -> {out:?}");
        assert_eq!(redact_common_shapes(&out), out, "not stable: {case:?}");
    }
}

#[test]
fn a_scheme_word_is_kept_and_its_credential_is_redacted() {
    assert_eq!(
        redact_common_shapes("authorization=Basic dXNlcjpwYXNz failed"),
        format!("authorization=Basic {REDACTED} failed")
    );
    assert_eq!(redact_common_shapes("Authorization: Bearer abc"), format!("Authorization: Bearer {REDACTED}"));
    assert_eq!(
        redact_common_shapes("Authorization: Bearer \"eyJhbGciOiJIUzI1NiJ9.secret.sig\""),
        format!("Authorization: Bearer \"{REDACTED}\"")
    );
    assert_eq!(
        redact_common_shapes("Authorization: Basic 'dXNlcjpwYXNz'"),
        format!("Authorization: Basic '{REDACTED}'")
    );
    assert_eq!(
        redact_common_shapes(r#"Authorization: Bearer \"secret\" next"#),
        format!(r#"Authorization: Bearer \"{REDACTED}\" next"#)
    );
    assert_eq!(redact_common_shapes("Authorization: Bearer \"\""), "Authorization: Bearer \"\"");
}

#[test]
fn a_quoted_value_keeps_its_quotes() {
    assert_eq!(redact_common_shapes("token=\"abc\" x"), format!("token=\"{REDACTED}\" x"));
    assert_eq!(redact_common_shapes("token='abc'"), format!("token='{REDACTED}'"));
    assert_eq!(redact_common_shapes("token=\"\""), "token=\"\"");
    // JSON-in-JSON escaped quotes (`\\\"`) do not terminate the redacted value early.
    assert_eq!(
        redact_common_shapes(r#"{\"password\":\"abc\\\"leaked\"}"#),
        format!(r#"{{\"password\":\"{REDACTED}\"}}"#)
    );
    // A JSON-in-JSON value ending in an escaped literal backslash (`\\\\\"`, 5 backslashes) still closes cleanly.
    assert_eq!(
        redact_common_shapes(r#"{\"password\":\"abc\\\\\" ,\"user\":\"bob\"}"#),
        format!(r#"{{\"password\":\"{REDACTED}\" ,\"user\":\"bob\"}}"#)
    );
}

#[test]
fn unrelated_colons_and_pairs_are_kept() {
    for s in [
        "error: not found at 10:30",
        "status: 500",
        "https://host:8080/p",
        "token://host/p",
        r"key:\/\/host",
        "name=\"bob\" id: 7",
        "monkey: banana",
    ] {
        assert_eq!(redact_common_shapes(s), s);
    }
}

proptest! {
    /// Redacting twice equals redacting once, for any text and for texts built from the leaky shapes.
    #[test]
    fn redaction_is_idempotent(text in "(\\PC|https?://|:\\\\/\\\\/|%3A%2F%2F|%40|@|\"|\\?|&|token=|sig=|Bearer |Basic |authorization: |Cookie: |password\":\"|token=\"|'|\\\\|:|=|ghp_|[a-zA-Z0-9]{0,24}){0,12}") {
        let once = redact_common_shapes(&text);
        prop_assert_eq!(redact_common_shapes(&once), once);
    }

    /// A planted password never survives, whatever surrounds it or which shape carries it.
    #[test]
    fn a_planted_secret_never_survives(
        pre in "[a-z ]{0,8}",
        post in "[a-z ]{0,8}",
        shape in 0usize..14,
    ) {
        let secret = "Zq9xPlantedSecret7";
        let text = match shape {
            0 => format!("{pre}https://bot:{secret}@host/p{post}"),
            1 => format!("{pre}https:\\/\\/bot:{secret}@host\\/p{post}"),
            2 => format!("{pre}https%3A%2F%2Fbot%3A{secret}%40host{post}"),
            3 => format!("{pre}https://host/p?access_token={secret}&x=1{post}"),
            4 => format!("{pre}{{\"url\":\"postgres://u:p\\\"{secret}@host/db\"}}{post}"),
            5 => format!("{pre} BeArEr\t {secret} {post}"),
            6 => format!("{pre} Authorization: Bearer \"{secret}\" {post}"),
            7 => format!("{pre} Authorization: Basic '{secret}' {post}"),
            8 => format!("{pre} Cookie: sid={secret}; theme=dark{post}"),
            9 => format!("{pre} Set-Cookie: session={secret}; Path=/; HttpOnly{post}"),
            10 => format!("{pre} X-Api-Key: {secret} {post}"),
            11 => format!("{pre}{{\"password\":\"{secret}\"}}{post}"),
            12 => format!("{pre}{{\\\"password\\\":\\\"a\\\\\\\"{secret}\\\"}}{post}"),
            _ => format!("{pre} token=\"{secret}\" ghp_{secret} npm_{secret} pypi-{secret} {post}"),
        };
        prop_assert!(!redact_common_shapes(&text).contains(secret), "{text}");
    }
}

#[test]
fn an_aws_access_key_id_is_redacted_whole() {
    for id in ["AKIAIOSFODNN7EXAMPLE", "ASIAY34FZKBOKMUTVV7A"] {
        let out = redact_common_shapes(&format!("using key {id}, region us-east-1"));
        assert_eq!(out, format!("using key {REDACTED}, region us-east-1"));
    }
}

#[test]
fn an_aws_lookalike_is_kept() {
    for kept in [
        "AKIA0123456789ABCDE",   // 15 characters after the prefix
        "AKIAIOSFODNN7EXAMPLEX", // part of a longer word
        "AKIAiosfodnn7example",  // lowercase
        "xAKIAIOSFODNN7EXAMPLE", // starts inside a word
    ] {
        assert_eq!(redact_common_shapes(kept), kept);
    }
}

const JWT: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";

#[test]
fn a_jwt_is_redacted_whole() {
    assert_eq!(redact_common_shapes(&format!("rejected {JWT}: expired")), format!("rejected {REDACTED}: expired"));
    // A sentence's period after the token is kept, and does not stop the token being found.
    assert_eq!(redact_common_shapes(&format!("invalid token {JWT}.")), format!("invalid token {REDACTED}."));
    assert_eq!(redact_common_shapes(&format!("bad {JWT}.\nnext")), format!("bad {REDACTED}.\nnext"));
    // Unsigned (`alg: none`) and encrypted (five segments) tokens.
    let unsigned = "eyJhbGciOiJub25lIn0.eyJzdWIiOiIxMjM0In0.";
    assert_eq!(redact_common_shapes(unsigned), REDACTED);
    let encrypted =
        "eyJhbGciOiJSU0EtT0FFUCJ9.aaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbb.cccccccccccccccccccc.dddddddddddddddd";
    assert_eq!(redact_common_shapes(encrypted), REDACTED);
}

#[test]
fn a_jwt_lookalike_is_kept() {
    for kept in ["eyJhbGci", "eyJhbGciOiJIUzI1NiJ9.short.sig", "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0"] {
        assert_eq!(redact_common_shapes(kept), kept);
    }
}

const PEM: &str = "-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEAu1SU1LfVLPHCozMxH2Mo4lgOEePzNm0tRgeLezV6ffAt0gun\n-----END RSA PRIVATE KEY-----";

#[test]
fn a_pem_private_key_block_is_redacted_whole() {
    assert_eq!(redact_common_shapes(&format!("bad key:\n{PEM}\nretry")), format!("bad key:\n{REDACTED}\nretry"));
    for label in ["PRIVATE KEY", "ENCRYPTED PRIVATE KEY", "OPENSSH PRIVATE KEY", "EC PRIVATE KEY"] {
        let block = format!("-----BEGIN {label}-----\nb3BlbnNzaC1rZXktdjE=\n-----END {label}-----");
        assert_eq!(redact_common_shapes(&block), REDACTED, "{label}");
    }
}

#[test]
fn a_cut_or_json_escaped_pem_block_is_still_hidden() {
    let cut = "key: -----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC";
    assert_eq!(redact_common_shapes(cut), format!("key: {REDACTED}"));
    let escaped = r#"{"pem":"-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkq\n-----END PRIVATE KEY-----","ok":true}"#;
    let out = redact_common_shapes(escaped);
    assert_eq!(out, format!(r#"{{"pem":"{REDACTED}","ok":true}}"#));
}

#[test]
fn a_certificate_or_public_key_is_kept() {
    for label in ["CERTIFICATE", "PUBLIC KEY"] {
        let block = format!("-----BEGIN {label}-----\nMIIBIjANBgkqhkiG9w0BAQEFAAOC\n-----END {label}-----");
        assert_eq!(redact_common_shapes(&block), block, "{label}");
    }
}

#[test]
fn from_error_redacts_the_new_shapes() {
    let err = std::io::Error::other(format!("auth failed for AKIAIOSFODNN7EXAMPLE with {JWT}"));
    let rendered = DomainError::from_error(ErrorCode::Unauthorized, &err).render(michi_core::OutputFormat::Text);
    assert!(!rendered.contains("AKIAIOSFODNN7EXAMPLE") && !rendered.contains("eyJ"), "{rendered}");
}

// JSON-escaped text: `\n` is a backslash and an `n`, so a shape right after an escape follows a letter. These all came
// back unchanged before the escape counted as a boundary.

#[test]
fn a_pem_private_key_after_a_json_escaped_newline_is_redacted() {
    let text = r#"upload failed: {"tls.pem":"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n-----BEGIN RSA PRIVATE KEY-----\nMIIE\n-----END RSA PRIVATE KEY-----\n"}"#;
    let want = format!(
        r#"upload failed: {{"tls.pem":"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n{REDACTED}\n"}}"#
    );
    assert_eq!(redact_common_shapes(text), want);
}

#[test]
fn a_pem_private_key_glued_to_a_word_is_redacted() {
    // The header is unmistakable on its own, so it needs no boundary before it.
    let text = "blob-----BEGIN PRIVATE KEY-----\nMIIE\n-----END PRIVATE KEY----- sent";
    assert_eq!(redact_common_shapes(text), format!("blob{REDACTED} sent"));
}

#[test]
fn shapes_after_a_json_escape_are_redacted() {
    let cases = [
        (r#"{"msg":"bad creds\nAKIAIOSFODNN7EXAMPLE"}"#.to_owned(), format!(r#"{{"msg":"bad creds\n{REDACTED}"}}"#)),
        (r"a\tAKIAIOSFODNN7EXAMPLE".to_owned(), format!(r"a\t{REDACTED}")),
        (r"a\rASIAY34FZKBOKMUTVV7A".to_owned(), format!(r"a\r{REDACTED}")),
        (r"key \u003cAKIAIOSFODNN7EXAMPLE\u003e".to_owned(), format!(r"key \u003c{REDACTED}\u003e")),
        (format!(r#"{{"m":"token\n{JWT}"}}"#), format!(r#"{{"m":"token\n{REDACTED}"}}"#)),
        (r#"{"m":"x\nghp_abcdefghijklmnopqrstuvwxyz0123"}"#.to_owned(), format!(r#"{{"m":"x\n{REDACTED}"}}"#)),
        (r"auth\nBearer abcdefghijklmnopqrstuvwxyz".to_owned(), format!(r"auth\nBearer {REDACTED}")),
    ];
    for (text, want) in cases {
        assert_eq!(redact_common_shapes(&text), want, "{text}");
    }
}

#[test]
fn shapes_next_to_a_non_ascii_letter_are_redacted() {
    let cases = [
        ("密钥AKIAIOSFODNN7EXAMPLE".to_owned(), format!("密钥{REDACTED}")),
        ("AKIAIOSFODNN7EXAMPLE密钥".to_owned(), format!("{REDACTED}密钥")),
        (format!("令牌{JWT}"), format!("令牌{REDACTED}")),
        ("clé:ghp_abcdefghijklmnopqrstuvwxyz0123".to_owned(), format!("clé:{REDACTED}")),
        ("éghp_abcdefghijklmnopqrstuvwxyz0123".to_owned(), format!("é{REDACTED}")),
    ];
    for (text, want) in cases {
        assert_eq!(redact_common_shapes(&text), want, "{text}");
    }
}

#[test]
fn a_shape_glued_to_an_ascii_word_is_still_kept() {
    for kept in [
        "myAKIAIOSFODNN7EXAMPLE",
        "x9AKIAIOSFODNN7EXAMPLE",
        // An escaped backslash and a plain `n`: the `n` is a letter of the word, not an escape.
        r"C:\\nAKIAIOSFODNN7EXAMPLE",
        r"a\\tAKIAIOSFODNN7EXAMPLE",
        // Only JSON's escape letters count.
        r"a\xAKIAIOSFODNN7EXAMPLE",
        r"a\u00AKIAIOSFODNN7EXAMPLE",
    ] {
        assert_eq!(redact_common_shapes(kept), kept);
    }
}

#[test]
fn a_jwt_after_a_dash_underscore_or_dot_is_redacted() {
    for sep in ["-", "_", "."] {
        let text = format!("id{sep}{JWT} rejected");
        assert_eq!(redact_common_shapes(&text), format!("id{sep}{REDACTED} rejected"), "{text}");
    }
}

#[test]
fn a_jwt_followed_by_a_dotted_word_keeps_the_word() {
    let cases = [
        (format!("saved to {JWT}.txt"), format!("saved to {REDACTED}.txt")),
        (format!("saved to {JWT}.txt.gz"), format!("saved to {REDACTED}.txt.gz")),
        (format!("{JWT}.{JWT}"), format!("{REDACTED}.{REDACTED}")),
        (format!("{JWT}.{JWT}.{JWT}"), format!("{REDACTED}.{REDACTED}.{REDACTED}")),
    ];
    for (text, want) in cases {
        assert_eq!(redact_common_shapes(&text), want, "{text}");
    }
    let encrypted =
        "eyJhbGciOiJSU0EtT0FFUCJ9.aaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbb.cccccccccccccccccccc.dddddddddddddddd";
    assert_eq!(redact_common_shapes(&format!("{encrypted}.txt")), format!("{REDACTED}.txt"));
}

#[test]
fn eyj_text_that_is_not_a_jwt_is_kept() {
    for kept in [
        "eyJustKidding",
        "file-eyJhbGciOiJIUzI1NiJ9.txt",
        "data.eyJhbGciOiJIUzI1NiJ9.short.sig",
        "a.eyJ.eyJ.eyJ.eyJ.eyJ",
        "x_eyJabcdefgh_eyJabcdefgh",
    ] {
        assert_eq!(redact_common_shapes(kept), kept);
    }
}

#[test]
fn a_match_never_swallows_a_following_bearer_credential() {
    // A token tail runs over `=` and letters, so it must stop before a `bearer` credential that begins inside it.
    for (input, credential) in [
        (
            r#"{"env":"HOME=/root\nnpm_config_registry_header=Bearer abcdefghijklmnopqrstuvwxyz"}"#,
            "abcdefghijklmnopqrstuvwxyz",
        ),
        ("日志npm_abcdefghijklmnopqrstu=Bearer zyxwvutsrqponmlkjihg9876", "zyxwvutsrqponmlkjihg9876"),
        ("HOME=/root npm_config_registry_header=Bearer abcdefghijklmnopqrstuvwxyz", "abcdefghijklmnopqrstuvwxyz"),
    ] {
        let out = michi_core::redact::redact_common_shapes(input);
        assert!(!out.contains(credential), "{input:?} leaked the credential: {out:?}");
        assert!(out.contains("Bearer [REDACTED]"), "{input:?}: {out:?}");
    }
}

#[test]
fn a_pem_private_key_glued_to_a_token_or_jwt_is_redacted() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    for input in [
        "{\"k\":\"a\\nghp_abcdefghijklmnopqrstuvwxyz0123-----BEGIN RSA PRIVATE KEY-----\\nSECRETBODY\\n-----END RSA PRIVATE KEY-----\"}".to_owned(),
        format!("x id-{jwt}-----BEGIN RSA PRIVATE KEY-----\nSECRETBODY\n-----END RSA PRIVATE KEY-----"),
        "密ghp_thexghp_.-----BEGIN RSA PRIVATE KEY-----\nSECRETBODY123\n-----END RSA PRIVATE KEY-----".to_owned(),
        "Bearer -----BEGIN RSA PRIVATE KEY-----\nSECRETBODY\n-----END RSA PRIVATE KEY-----".to_owned(),
    ] {
        let out = michi_core::redact::redact_common_shapes(&input);
        assert!(!out.contains("SECRETBODY"), "{input:?} leaked the key body: {out:?}");
    }
}

#[test]
fn jwts_glued_together_are_redacted_whole() {
    // A signature runs over `_`, `-` and letters, so the first token's last segment swallows the next token's header.
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    for (input, expected) in [
        (format!("x {jwt}_{jwt} y"), "x [REDACTED] y".to_owned()),
        (format!("x {jwt}a{jwt} y"), "x [REDACTED] y".to_owned()),
        (format!("x {jwt}-id-{jwt} y"), "x [REDACTED] y".to_owned()),
        (format!("x {jwt}_{jwt}_{jwt}.txt"), "x [REDACTED].txt".to_owned()),
        (format!("x {jwt}_ghp_abcdefghijklmnopqrstuvwxyz0123456789 y"), "x [REDACTED] y".to_owned()),
        (format!("the\\n{jwt}a{jwt}gho_ABCDEFGHIJKLMNOPQRSTUV1239Bearertoken"), "the\\n[REDACTED]".to_owned()),
    ] {
        assert_eq!(michi_core::redact::redact_common_shapes(&input), expected, "{input:?}");
    }
}

#[test]
fn a_jwt_glued_to_an_encrypted_jwt_or_inside_a_middle_segment_is_redacted_whole() {
    let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
    let jwe = "eyJhbGciOiJSU0EtT0FFUCJ9.OKOawDo13gRp2ojaHV7LFpZcgV7T6DVZKTyKOMTYUmKoTCVJRgckCL9kiMT03JGe.48V1_ALb6US04U3b.\
               5eym8TW_c8SuK0ltJ3rpYIxOeDQx7TALvtu6UG9oMo4vpzs9tX_EFShS8iB7j6jiSdiwkIr3ajwQzaBtQD_A.XFBoMXUZodetZdvTiFvSkQ";
    for (input, expected) in [
        (format!("x {jwt}_{jwe} y"), "x [REDACTED] y"),
        (format!("x {jwt}a{jwe} y"), "x [REDACTED] y"),
        (format!("x {jwt}_{jwt}_{jwe} y"), "x [REDACTED] y"),
        (format!("x {jwe}_{jwt} y"), "x [REDACTED] y"),
        (format!("x {jwe}.txt"), "x [REDACTED].txt"),
        (format!("eyJxxABCDEFGHIJKLMNOP.ghp_abcdefghijklmnopqrstuvwxyz0123a{jwt} y"), "[REDACTED] y"),
        (format!("x eyJabcdefgh.abcdefgh_{jwt} y"), "x [REDACTED] y"),
        (format!("x {jwt}.{jwt} y"), "x [REDACTED].[REDACTED] y"),
    ] {
        assert_eq!(michi_core::redact::redact_common_shapes(&input), expected, "{input:?}");
    }
}

#[test]
fn a_pgp_private_key_block_is_redacted() {
    let block =
        "-----BEGIN PGP PRIVATE KEY BLOCK-----\n\nlQOYBGXsecretBODY\n=abcd\n-----END PGP PRIVATE KEY BLOCK-----";
    for (input, expected) in [
        (format!("key: {block} done"), "key: [REDACTED] done".to_owned()),
        (format!("blob{block}"), "blob[REDACTED]".to_owned()),
        // Cut short: the key is hidden to the end of the text.
        ("x -----BEGIN PGP PRIVATE KEY BLOCK-----\nlQOYBGXsecretBODY".to_owned(), "x [REDACTED]".to_owned()),
    ] {
        assert_eq!(michi_core::redact::redact_common_shapes(&input), expected, "{input:?}");
    }
    // A public key or a signature is not secret.
    for kept in [
        "-----BEGIN PGP PUBLIC KEY BLOCK-----\nmQINBGXpublic\n-----END PGP PUBLIC KEY BLOCK-----",
        "-----BEGIN PGP SIGNATURE-----\niQIzBAEBCgAd\n-----END PGP SIGNATURE-----",
        "-----BEGIN PGP MESSAGE-----\nhQEMA\n-----END PGP MESSAGE-----",
    ] {
        assert_eq!(michi_core::redact::redact_common_shapes(kept), kept);
    }
}
