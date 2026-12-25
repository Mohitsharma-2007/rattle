//! Tests for `negotiate`: the RFC's examples, the q-value grammar, the
//! matching rules and the limits.

use crate::negotiate::{
    choose_encoding, choose_language, choose_media, encoding_weight, language_weight, media_weight, parse,
    Weight, MAX_ELEMENTS,
};

fn w(n: u16) -> Weight {
    Weight(n)
}

#[test]
fn q_values_are_zero_to_one_with_at_most_three_decimals() {
    let elements = parse("a;q=0, b;q=0.5, c;q=0.123, d;q=1, e;q=1.0, f;q=1.000");
    assert_eq!(elements.len(), 6);
    assert_eq!(elements[0].weight, w(0));
    assert_eq!(elements[1].weight, w(500));
    assert_eq!(elements[2].weight, w(123));
    assert_eq!(elements[3].weight, w(1000));
    assert_eq!(elements[4].weight, w(1000));
    assert_eq!(elements[5].weight, w(1000));
    let elements = parse("a, b");
    assert_eq!(elements[0].weight, w(1000));
    assert_eq!(elements[1].weight, w(1000));
}

#[test]
fn malformed_q_values_make_the_element_be_ignored() {
    for bad in ["a;q=2", "a;q=-1", "a;q=0.1234", "a;q=1.001", "a;q=1.1", "a;q=x", "a;q=", "a;q=.5"] {
        let elements = parse(bad);
        assert!(elements.is_empty(), "{bad:?} should be ignored, got {elements:?}");
    }
    let elements = parse("a;q=0.");
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0].weight, w(0));
    let elements = parse("a;q=1.");
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0].weight, w(1000));
}

#[test]
fn the_rfc_accept_example_prefers_the_specific_range_over_the_wildcard() {
    let accept = parse("audio/*; q=0.2, audio/basic");
    let offers = ["audio/basic", "audio/mpeg", "video/mp4"];
    assert_eq!(media_weight(&accept, "audio/basic"), w(1000));
    assert_eq!(media_weight(&accept, "audio/mpeg"), w(200));
    assert_eq!(media_weight(&accept, "video/mp4"), w(0));
    assert_eq!(choose_media(&accept, &offers), Some("audio/basic"));
}

#[test]
fn a_specific_range_beats_a_wildcard_regardless_of_order() {
    let accept = parse("text/*, text/html");
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    assert_eq!(media_weight(&accept, "text/plain"), w(1000));
    let accept = parse("text/html, text/*");
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    assert_eq!(media_weight(&accept, "text/plain"), w(1000));
}

#[test]
fn q_zero_refuses_an_offer() {
    let accept = parse("text/html;q=0, text/*;q=0.5");
    assert_eq!(media_weight(&accept, "text/html"), w(0));
    assert_eq!(media_weight(&accept, "text/plain"), w(500));
    let offers = ["text/html", "text/plain"];
    assert_eq!(choose_media(&accept, &offers), Some("text/plain"));
    let accept = parse("text/html;q=0");
    assert_eq!(choose_media(&accept, &["text/html"]), None);
}

#[test]
fn accept_parameters_must_match_the_offer() {
    let accept = parse("text/html;level=1, text/html;q=0.5");
    assert_eq!(media_weight(&accept, "text/html;level=1"), w(1000));
    assert_eq!(media_weight(&accept, "text/html;level=2"), w(500));
    assert_eq!(media_weight(&accept, "text/html"), w(500));
}

#[test]
fn a_charset_matches_without_case_and_other_parameters_exactly() {
    // RFC 9110 section 8.3.2: charset names are case-insensitive.
    let accept = parse("application/json;charset=UTF-8");
    assert_eq!(media_weight(&accept, "application/json;charset=utf-8"), w(1000));
    assert_eq!(media_weight(&accept, "application/json;Charset=\"Utf-8\""), w(1000));
    assert_eq!(media_weight(&accept, "application/json;charset=utf-16"), w(0));
    let accept = parse("text/html;charset=UTF-8, */*;q=0.1");
    assert_eq!(media_weight(&accept, "text/html;charset=utf-8"), w(1000));
    // Section 8.3.1 leaves the case of any other value to its parameter.
    let accept = parse("application/json;profile=\"A\"");
    assert_eq!(media_weight(&accept, "application/json;profile=\"A\""), w(1000));
    assert_eq!(media_weight(&accept, "application/json;profile=\"a\""), w(0));
}

#[test]
fn the_rfc_accept_encoding_example_handles_identity_and_wildcard() {
    let accept = parse("gzip, identity;q=0.5, *;q=0");
    assert_eq!(encoding_weight(&accept, "gzip"), w(1000));
    assert_eq!(encoding_weight(&accept, "identity"), w(500));
    assert_eq!(encoding_weight(&accept, "deflate"), w(0));
    let offers = ["gzip", "identity", "deflate"];
    assert_eq!(choose_encoding(&accept, &offers), Some("gzip"));
}

#[test]
fn identity_is_acceptable_by_default_unless_refused() {
    assert_eq!(encoding_weight(&[], "gzip"), w(1000));
    assert_eq!(encoding_weight(&[], "identity"), w(1000));
    let accept = parse("gzip");
    assert_eq!(encoding_weight(&accept, "identity"), w(1));
    assert_eq!(encoding_weight(&accept, "deflate"), w(0));
    let accept = parse("identity;q=0");
    assert_eq!(encoding_weight(&accept, "identity"), w(0));
    assert_eq!(encoding_weight(&accept, "gzip"), w(0));
    let accept = parse("*;q=0");
    assert_eq!(encoding_weight(&accept, "identity"), w(0));
    assert_eq!(encoding_weight(&accept, "gzip"), w(0));
    let accept = parse("*;q=0, identity;q=1");
    assert_eq!(encoding_weight(&accept, "identity"), w(1000));
    assert_eq!(encoding_weight(&accept, "gzip"), w(0));
    let accept = parse("*;q=0.5");
    assert_eq!(encoding_weight(&accept, "identity"), w(500));
    assert_eq!(encoding_weight(&accept, "gzip"), w(500));
}

#[test]
fn the_rfc4647_accept_language_example_matches_by_prefix() {
    let accept = parse("da, en-gb;q=0.8, en;q=0.7");
    assert_eq!(language_weight(&accept, "da"), w(1000));
    assert_eq!(language_weight(&accept, "en-gb"), w(800));
    assert_eq!(language_weight(&accept, "en"), w(700));
    assert_eq!(language_weight(&accept, "en-us"), w(700));
    assert_eq!(language_weight(&accept, "fr"), w(0));
    let offers = ["da", "en-gb", "en", "fr"];
    assert_eq!(choose_language(&accept, &offers), Some("da"));
}

#[test]
fn language_ranges_match_by_prefix_but_not_mid_word() {
    let accept = parse("en");
    assert_eq!(language_weight(&accept, "en"), w(1000));
    assert_eq!(language_weight(&accept, "en-US"), w(1000));
    assert_eq!(language_weight(&accept, "en-gb"), w(1000));
    assert_eq!(language_weight(&accept, "english"), w(0));
    assert_eq!(language_weight(&accept, "e"), w(0));
    let accept = parse("en, en-US;q=0.5");
    assert_eq!(language_weight(&accept, "en-US"), w(500));
    assert_eq!(language_weight(&accept, "en-GB"), w(1000));
    let accept = parse("*;q=0.1");
    assert_eq!(language_weight(&accept, "fr"), w(100));
    assert_eq!(language_weight(&accept, "en"), w(100));
}

#[test]
fn matching_is_case_insensitive() {
    let accept = parse("Text/HTML, GZIP, EN-us");
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    assert_eq!(media_weight(&accept, "TEXT/HTML"), w(1000));
    assert_eq!(encoding_weight(&accept, "gzip"), w(1000));
    assert_eq!(encoding_weight(&accept, "GZIP"), w(1000));
    assert_eq!(language_weight(&accept, "en-us"), w(1000));
    assert_eq!(language_weight(&accept, "EN-US"), w(1000));
}

#[test]
fn malformed_elements_are_ignored_never_a_panic() {
    let elements = parse("");
    assert!(elements.is_empty());
    let elements = parse(",,,");
    assert!(elements.is_empty());
    let elements = parse(" , , ");
    assert!(elements.is_empty());
    let elements = parse("text/html, ;q=0.5, , application/json;q=0.9");
    assert_eq!(elements.len(), 2);
    assert_eq!(elements[0].range, "text/html");
    assert_eq!(elements[1].range, "application/json");
    let elements = parse("text/html;q=abc, application/json");
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0].range, "application/json");
    let elements = parse(";q=0.5");
    assert!(elements.is_empty());
}

#[test]
fn at_most_max_elements_are_read() {
    let many = (0..MAX_ELEMENTS + 10)
        .map(|i| format!("range{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let elements = parse(&many);
    assert_eq!(elements.len(), MAX_ELEMENTS);
    assert_eq!(elements[0].range, "range0");
    assert_eq!(elements[MAX_ELEMENTS - 1].range, format!("range{}", MAX_ELEMENTS - 1));
}

#[test]
fn an_empty_accept_list_means_no_preference() {
    let offers = ["text/html", "application/json"];
    assert_eq!(choose_media(&[], &offers), Some("text/html"));
    assert_eq!(choose_encoding(&[], &offers), Some("text/html"));
    assert_eq!(choose_language(&[], &offers), Some("text/html"));
    assert_eq!(choose_media(&[], &[]), None);
}

#[test]
fn choose_picks_the_highest_weight_and_breaks_ties_by_order() {
    let accept = parse("text/html;q=0.5, application/json;q=0.9");
    let offers = ["text/html", "application/json", "text/plain"];
    assert_eq!(choose_media(&accept, &offers), Some("application/json"));
    let accept = parse("text/html, application/json");
    assert_eq!(choose_media(&accept, &offers), Some("text/html"));
    let accept = parse("image/png");
    assert_eq!(choose_media(&accept, &offers), None);
}

#[test]
fn parameters_before_q_are_kept_and_after_q_are_dropped() {
    let elements = parse("text/html;level=1;q=0.5;ext=ignored");
    assert_eq!(elements.len(), 1);
    assert_eq!(elements[0].range, "text/html");
    assert_eq!(elements[0].weight, w(500));
    assert_eq!(elements[0].params, vec![("level".to_string(), "1".to_string())]);
}

#[test]
fn weight_ordering_and_raw_value() {
    assert!(w(0) < w(1));
    assert!(w(500) < w(1000));
    assert_eq!(w(123).raw(), 123);
    assert_eq!(Weight::ZERO, w(0));
    assert_eq!(Weight::ONE, w(1000));
}

#[test]
fn element_equality() {
    let a = parse("text/html;q=0.5");
    let b = parse("text/html;q=0.5");
    assert_eq!(a, b);
    let c = parse("text/html");
    assert_ne!(a, c);
}

#[test]
fn media_type_with_parameters_in_the_offer() {
    let accept = parse("text/html");
    assert_eq!(media_weight(&accept, "text/html;level=1"), w(1000));
    let accept = parse("text/html;level=1");
    assert_eq!(media_weight(&accept, "text/html;level=1"), w(1000));
    assert_eq!(media_weight(&accept, "text/html"), w(0));
    assert_eq!(media_weight(&accept, "text/html;level=2"), w(0));
}

#[test]
fn wildcard_subtype_and_wildcard_type() {
    let accept = parse("text/*");
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    assert_eq!(media_weight(&accept, "text/plain"), w(1000));
    assert_eq!(media_weight(&accept, "application/json"), w(0));
    let accept = parse("*/*");
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    assert_eq!(media_weight(&accept, "application/json"), w(1000));
    assert_eq!(media_weight(&accept, "image/png"), w(1000));
}

#[test]
fn most_specific_range_wins_among_several_matches() {
    let accept = parse("text/*;q=0.3, text/html;q=0.7, text/html;level=1, text/html;level=2;q=0.4, */*;q=0.5");
    assert_eq!(media_weight(&accept, "text/html;level=1"), w(1000));
    assert_eq!(media_weight(&accept, "text/html;level=2"), w(400));
    assert_eq!(media_weight(&accept, "text/html"), w(700));
    assert_eq!(media_weight(&accept, "text/plain"), w(300));
    assert_eq!(media_weight(&accept, "image/jpeg"), w(500));
}

#[test]
fn a_quoted_string_parameter_may_hold_a_comma_or_a_semicolon() {
    // RFC 9110 section 12.5.1 lets a media range carry parameters and a
    // parameter value may be a quoted-string (section 5.6.2), which may
    // hold ',' and ';'. The one representation the client accepted must
    // not be refused.
    let accept = parse("text/html;foo=\"a,b\"");
    assert_eq!(accept.len(), 1);
    assert_eq!(accept[0].range, "text/html");
    assert_eq!(accept[0].params, vec![("foo".to_string(), "a,b".to_string())]);
    assert_eq!(media_weight(&accept, "text/html;foo=\"a,b\""), w(1000));
    assert_eq!(media_weight(&accept, "text/html"), w(0));
    assert_eq!(choose_media(&accept, &["text/html;foo=\"a,b\""]), Some("text/html;foo=\"a,b\""));

    // With a competitor the quoted offer wins, as the RFC gives it 0.9
    // against 0.5.
    let accept = parse("text/html;foo=\"a,b\";q=0.9, text/plain;q=0.5");
    let offers = ["text/html;foo=\"a,b\"", "text/plain"];
    assert_eq!(choose_media(&accept, &offers), Some("text/html;foo=\"a,b\""));

    // A semicolon inside quotes does not split the element, and a token
    // value and the same value as a quoted-string are one parameter.
    let accept = parse("text/html;foo=\"a;b\"");
    assert_eq!(accept.len(), 1);
    assert_eq!(media_weight(&accept, "text/html;foo=\"a;b\""), w(1000));
    let accept = parse("text/html;foo=a");
    assert_eq!(media_weight(&accept, "text/html;foo=\"a\""), w(1000));
}

#[test]
fn an_unterminated_or_escaped_quoted_string_is_handled_without_a_panic() {
    // The quote never closes, so a comma stays inside it and the
    // parameter value is malformed: the element is ignored.
    assert!(parse("text/html;foo=\"a,b").is_empty());
    assert!(parse("text/html;foo=\"").is_empty());
    assert!(parse("text/html;foo=\"a,b, text/plain").is_empty());
    // A backslash escapes the next character inside quotes, so an
    // escaped quote does not close the quoted-string.
    let accept = parse("text/html;foo=\"a\\\"b,c\"");
    assert_eq!(accept.len(), 1);
    assert_eq!(accept[0].params, vec![("foo".to_string(), "a\"b,c".to_string())]);
    assert_eq!(media_weight(&accept, "text/html;foo=\"a\\\"b,c\""), w(1000));
}

#[test]
fn a_wildcard_type_with_a_concrete_subtype_is_not_a_media_range() {
    // RFC 9110 section 12.5.1 allows the wildcard only as `*/*` or
    // `type/*`; `*/json` is no media range, so the element is ignored
    // and json is left unmatched.
    let accept = parse("*/json;q=0.1, text/html");
    assert_eq!(accept.len(), 1);
    assert_eq!(accept[0].range, "text/html");
    assert_eq!(media_weight(&accept, "application/json"), w(0));
    assert_eq!(media_weight(&accept, "text/html"), w(1000));
    let offers = ["application/json", "text/html"];
    assert_eq!(choose_media(&accept, &offers), Some("text/html"));
    assert!(parse("*/json").is_empty());
    assert!(parse("*/").is_empty());
    // The real wildcards still match.
    let accept = parse("*/*;q=0.1, text/*;q=0.2");
    assert_eq!(media_weight(&accept, "application/json"), w(100));
    assert_eq!(media_weight(&accept, "text/html"), w(200));
}

#[test]
fn a_range_that_is_no_media_range_is_ignored_for_accept() {
    // RFC 9110 section 12.5.1: a media range is `*/*`, `type/*` or
    // `type/subtype`. A bare `*`, `text/` or `text` is no media range,
    // so the element is ignored for `Accept`: with no media range left,
    // no preference was expressed and the first offer is chosen, not a
    // 406 for every request.
    let offers = ["text/html", "application/json"];
    for header in ["*", "text/", "text"] {
        let accept = parse(header);
        assert_eq!(media_weight(&accept, "text/html"), w(1000), "{header:?}");
        assert_eq!(choose_media(&accept, &offers), Some("text/html"), "{header:?}");
    }
    // Next to a well-formed range the malformed one changes nothing but
    // itself: `text/html;q=0.5` still applies and refuses the rest.
    let accept = parse("*, text/html;q=0.5");
    assert_eq!(media_weight(&accept, "text/html"), w(500));
    assert_eq!(media_weight(&accept, "application/json"), w(0));
    assert_eq!(choose_media(&accept, &offers), Some("text/html"));

    // A range holding a `/` that is no media range is ignored by the
    // shared parse itself, for every field: only `Accept` puts a `/` in
    // a range, so a fully malformed field means no preference there too.
    assert!(parse("text/").is_empty());
    assert!(parse("/html").is_empty());
    assert!(parse("text/html/extra").is_empty());
    assert!(parse("en/").is_empty());
    assert!(parse("gzip/").is_empty());
    assert_eq!(choose_language(&parse("en/"), &["en", "fr"]), Some("en"));
    assert_eq!(choose_encoding(&parse("gzip/"), &["gzip", "identity"]), Some("gzip"));
}

#[test]
fn a_range_that_is_not_a_token_is_ignored_and_refuses_nothing() {
    for value in ["text /html", "text/html extra", "gzip x", "en x", "a b/c", "\"gzip\""] {
        assert!(parse(value).is_empty(), "{value:?}");
    }
    assert_eq!(choose_media(&parse("text /html"), &["text/html"]), Some("text/html"));
    assert_eq!(encoding_weight(&parse("gzip x"), "gzip"), w(1000));
    assert_eq!(choose_language(&parse("en x"), &["en", "fr"]), Some("en"));
    // A well-formed neighbour still applies.
    assert_eq!(parse("gzip x, br;q=0.5").len(), 1);
}

#[test]
fn a_coding_the_client_names_beats_identity_it_did_not() {
    let offers = ["identity", "gzip"];
    assert_eq!(choose_encoding(&parse("br, gzip;q=0.8"), &offers), Some("gzip"));
    assert_eq!(choose_encoding(&parse("br"), &offers), Some("identity"));
    assert_eq!(choose_encoding(&parse("identity, gzip;q=0.8"), &offers), Some("identity"));
}

#[test]
fn a_listed_coding_beats_unlisted_identity_even_at_the_smallest_weight() {
    for q in ["0.001", "0.002", "0.5"] {
        for offers in [["identity", "gzip"], ["gzip", "identity"]] {
            let accept = parse(&format!("gzip;q={q}"));
            assert_eq!(choose_encoding(&accept, &offers), Some("gzip"), "{q} {offers:?}");
        }
    }
    // Identity that the client lists ties with another listed coding by offer order.
    let accept = parse("identity;q=0.001, gzip;q=0.001");
    assert_eq!(choose_encoding(&accept, &["identity", "gzip"]), Some("identity"));
    assert_eq!(choose_encoding(&accept, &["gzip", "identity"]), Some("gzip"));
    // A wildcard also lists identity for equal weights.
    let wildcard = parse("*;q=0.001");
    assert_eq!(choose_encoding(&wildcard, &["identity", "gzip"]), Some("identity"));
    // A refused coding leaves the acceptable identity.
    assert_eq!(choose_encoding(&parse("gzip;q=0"), &["identity", "gzip"]), Some("identity"));
}
