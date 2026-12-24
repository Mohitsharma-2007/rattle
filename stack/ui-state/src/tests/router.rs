use crate::router::{BadLink, History, Location, ParamError, Params, Route, Scroll, href, path_text};
use std::num::NonZeroU32;
use ui::element::Element;

mod pages;
use pages::Page;

#[test]
fn routes_round_trip_and_history_visits_three_pages() {
    for (page, path) in [
        (Page::Home, "/"),
        (Page::Post(42), "/blog/42"),
        (Page::NewTag, "/tags/new"),
        (
            Page::Tag("a/雪 +?#%".into()),
            "/tags/a%2F%E9%9B%AA%20%2B%3F%23%25",
        ),
    ] {
        assert_eq!(href(&page).unwrap(), path);
        assert_eq!(Location::<Page>::parse(path), Location::Page(page));
    }

    let mut history = History::new("/");
    assert!(!history.back());
    history.push(Page::Post(42)).unwrap();
    history.push(Page::Tag("rust".into())).unwrap();
    assert_eq!(history.current().view(), Element::text("Tag rust"));
    assert!(history.back());
    assert_eq!(history.current().view(), Element::text("Post 42"));
    assert!(history.back());
    assert_eq!(history.current().view(), Element::text("Home"));
    assert!(history.forward());
    assert_eq!(history.current().view(), Element::text("Post 42"));
    assert!(history.forward());
    assert_eq!(history.current().view(), Element::text("Tag rust"));
    assert!(!history.forward());
}

#[test]
fn a_new_branch_replaces_only_the_forward_entries() {
    let mut history = History::new("/missing");
    history.push(Page::Home).unwrap();
    history.push(Page::Post(1)).unwrap();
    history.push(Page::Post(2)).unwrap();
    assert!(history.back() && history.back());
    history.push(Page::NewTag).unwrap();
    assert!(!history.forward());
    assert_eq!(history.current(), &Location::Page(Page::NewTag));
    assert!(history.back() && history.back());
    assert_eq!(history.current().view(), Element::text("Missing /missing"));
}

#[test]
fn a_shadowed_or_unrepresentable_link_does_not_change_history() {
    let mut history = History::new("/");
    history.push(Page::Post(1)).unwrap();
    history.back();
    for name in ["new", "", ".", ".."] {
        assert_eq!(history.push(Page::Tag(name.into())), Err(BadLink));
    }
    assert_eq!(history.current(), &Location::Page(Page::Home));
    assert!(history.forward());
    assert_eq!(history.current(), &Location::Page(Page::Post(1)));
}

#[test]
fn bad_paths_do_not_match_and_parameters_decode_once() {
    for path in [
        "blog/4",
        "//blog/4",
        "/blog/not-a-number",
        "/blog/4294967296",
        "/blog/1/more",
        "/tags/",
        "/tags/a/b",
        "/tags/%",
        "/tags/%2",
        "/tags/%+a",
        "/tags/%ff",
        "/tags/%C3%28",
        "/tags/%2E.",
        "/tags/raw\\slash",
        "/tags/%5C..%5Csecret",
        "/tags/a%5Cb",
        "/tags/%00",
        "/tags/%0A",
        "/tags/%0D%0A",
        "/tags/%7F",
    ] {
        assert_eq!(
            Location::<Page>::parse(path),
            Location::NotFound(path.into())
        );
    }
    for path in ["/blog/7?q=7#m", "/blog/7#m"] {
        assert_eq!(Location::<Page>::parse(path), Location::Page(Page::Post(7)));
    }
    assert_eq!(
        Location::<Page>::parse("/tags/%252f+%2f"),
        Location::Page(Page::Tag("%2f+/".into()))
    );
    assert_eq!(
        Location::<Page>::parse("/search#step?x=%252f"),
        Location::Page(Page::Search {
            q: None,
            page: None,
            anchor: Some("step?x=%2f".into()),
        })
    );
    // Controls are refused even when escaped, in paths and fragments.
    for raw in ["%00", "%0A", "%0D%0A", "%1f", "%7f", "a%0Ab"] {
        assert_eq!(path_text(raw), None, "{raw:?}");
    }
    assert_eq!(path_text("a%20b"), Some("a b".into()));
    for value in ["%00", "%0A", "%0D%0A", "%7F"] {
        let fragment = format!("/search#{value}");
        assert_eq!(
            Location::<Page>::try_parse(&fragment),
            Err(ParamError::Fragment),
            "{fragment:?}"
        );
    }
}

#[test]
fn typed_query_and_fragment_round_trip_special_characters() {
    let search = Page::Search {
        q: Some("雪 +/&#?=%".into()),
        page: NonZeroU32::new(2),
        anchor: Some("a+b #%?".into()),
    };
    let link = href(&search).unwrap();
    assert_eq!(
        link,
        "/search?q=%E9%9B%AA%20%2B%2F%26%23%3F%3D%25&page=2#a%2Bb%20%23%25%3F"
    );
    let mut history = History::<Page>::new(&link);
    let alias = "/search?page=02&%71=雪+%2b/%26%23?=%25#a+b%20%23%25?";
    assert_eq!(Location::try_parse(alias), Ok(Location::Page(search)));
    assert_eq!(history.current(), &Location::parse(alias));
    history.push(Page::Home).unwrap();
    assert!(history.back());
    assert_eq!(history.current(), &Location::parse(&link));
}

#[test]
fn a_multiline_or_tab_query_value_round_trips_through_href() {
    for value in [
        "first line\r\nsecond\tline",
        "a\tb",
        "a\nb",
        "a\r\nb",
        "\t\r\n",
        "雪\r\n+",
    ] {
        let search = Page::Search {
            q: Some(value.into()),
            page: None,
            anchor: None,
        };
        let link = href(&search).unwrap();
        assert!(!link.chars().any(|c| c.is_ascii_control()), "{link:?}");
        assert_eq!(
            Location::<Page>::parse(&link),
            Location::Page(Page::Search {
                q: Some(value.into()),
                page: None,
                anchor: None,
            })
        );
        assert_eq!(Location::<Page>::try_parse(&link), Ok(Location::Page(search)));
    }
    assert_eq!(
        href(&Page::Search {
            q: Some("first line\r\nsecond\tline".into()),
            page: None,
            anchor: None,
        })
        .unwrap(),
        "/search?q=first%20line%0D%0Asecond%09line"
    );
    // A GET form hands over the same escapes without building an href.
    for (escaped, value) in [
        ("a%09b", "a\tb"),
        ("a%0Ab", "a\nb"),
        ("a%0D%0Ab", "a\r\nb"),
        ("%09%0A%0D", "\t\n\r"),
    ] {
        assert_eq!(
            Location::<Page>::parse(&format!("/search?q={escaped}")),
            Location::Page(Page::Search {
                q: Some(value.into()),
                page: None,
                anchor: None,
            })
        );
    }
}

#[test]
fn an_empty_field_is_different_from_a_missing_one() {
    let empty = Page::Search {
        q: Some(String::new()),
        page: None,
        anchor: Some(String::new()),
    };
    assert_eq!(href(&empty).unwrap(), "/search?q=#");
    assert_eq!(Location::parse("/search?q#"), Location::Page(empty));
    let missing = Page::Search {
        q: None,
        page: None,
        anchor: None,
    };
    assert_eq!(href(&missing).unwrap(), "/search");
    assert_eq!(
        Location::parse("/search?other=abc"),
        Location::Page(missing)
    );
}

#[test]
fn bad_query_values_report_the_field() {
    for value in ["abc", "", "0", "-1", "4294967296", "%", "%ff", "%C3%28"] {
        let url = format!("/search?page={value}");
        assert_eq!(
            Location::<Page>::try_parse(&url),
            Err(ParamError::Query("page".into()))
        );
        assert_eq!(
            Location::<Page>::parse(&url),
            Location::NotFound("/search".into())
        );
    }
    assert_eq!(
        Location::<Page>::try_parse("/search?%zz=1"),
        Err(ParamError::BadName)
    );
    assert_eq!(
        Location::<Page>::try_parse("/search?=1"),
        Err(ParamError::BadName)
    );
    assert_eq!(
        Location::<Page>::try_parse("/search?q=ok#%ff"),
        Err(ParamError::Fragment)
    );
    // Other controls are refused in a decoded query value, and the field is named.
    for value in ["%00", "%08", "%0B", "%0C", "%1B", "%1F", "%7F"] {
        let url = format!("/search?q={value}");
        assert_eq!(
            Location::<Page>::try_parse(&url),
            Err(ParamError::Query("q".into())),
            "{url:?}"
        );
    }
    // Only routes that read the fields validate them.
    assert_eq!(
        Location::<Page>::try_parse("/unknown?page=abc#%ff"),
        Ok(Location::NotFound("/unknown".into()))
    );
    assert_eq!(
        Location::<Page>::try_parse("/blog/1?page=abc#%ff"),
        Ok(Location::Page(Page::Post(1)))
    );
}

#[test]
fn escaped_names_cannot_hide_a_second_value() {
    for url in ["/search?page=1&page=2", "/search?p%61ge=abc&page=2"] {
        assert_eq!(
            Location::<Page>::try_parse(url),
            Err(ParamError::Duplicate("page".into()))
        );
    }
}

#[test]
fn a_dynamic_query_name_cannot_collide_with_a_fixed_one() {
    // The path names a filter, and the fragment selects a result by number.
    #[derive(Debug, PartialEq, Eq)]
    struct Filter(String, Option<u32>);
    impl Route for Filter {
        fn from_segments(parts: &[&str]) -> Option<Self> {
            let [name] = parts else { return None };
            Some(Self((*name).into(), None))
        }
        fn segments(&self) -> Vec<String> {
            vec![self.0.clone()]
        }
        fn query(&self) -> Vec<(&str, String)> {
            vec![("mode", "list".into()), (&self.0, "yes".into())]
        }
        fn with_params(self, params: Params<'_>) -> Result<Self, ParamError> {
            Ok(Self(self.0, params.fragment()?))
        }
        fn fragment(&self) -> Option<String> {
            self.1.map(|n| n.to_string())
        }
        fn view(&self) -> Element {
            Element::text(&self.0)
        }
        fn not_found(path: &str) -> Element {
            Element::text(path)
        }
    }

    let route = Filter("a+b&=".into(), Some(3));
    let link = href(&route).unwrap();
    assert_eq!(link, "/a%2Bb%26%3D?mode=list&a%2Bb%26%3D=yes#3");
    assert_eq!(Location::try_parse(&link), Ok(Location::Page(route)));
    assert_eq!(
        Location::<Filter>::try_parse("/x?mode=list#abc"),
        Err(ParamError::Fragment)
    );
    assert_eq!(href(&Filter("mode".into(), None)), Err(BadLink));
}

#[test]
fn going_back_restores_the_scroll_and_a_new_page_starts_at_the_top_or_its_fragment() {
    let mut history = History::<Page>::new("/");
    assert_eq!(history.scroll(), Scroll::Top);
    history.remember_scroll(0, 1200);
    history.push(Page::Post(7)).unwrap();
    assert_eq!(history.scroll(), Scroll::Top);
    history.remember_scroll(0, 300);
    history.navigate("/search?q=rust#results").unwrap();
    assert_eq!(history.scroll(), Scroll::Fragment("results".into()));

    // Back and forward land where each page was left.
    assert!(history.back());
    assert_eq!(history.scroll(), Scroll::At { x: 0, y: 300 });
    assert!(history.back());
    assert_eq!(history.scroll(), Scroll::At { x: 0, y: 1200 });
    history.remember_scroll(40, 900);
    assert!(history.forward() && history.back());
    assert_eq!(history.scroll(), Scroll::At { x: 40, y: 900 });

    // A new branch from here starts at the top, and so does a page put in
    // place of a scrolled one; the pages behind keep theirs.
    history.push(Page::Post(8)).unwrap();
    assert_eq!(history.scroll(), Scroll::Top);
    history.remember_scroll(0, 50);
    history.replace(Page::Post(9)).unwrap();
    assert_eq!(history.scroll(), Scroll::Top);
    assert!(history.back());
    assert_eq!(history.scroll(), Scroll::At { x: 40, y: 900 });
}
