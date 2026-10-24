use webfold::{render, to_blocks};

fn markdown(html: &str, page: &str) -> String {
    render(&to_blocks(html, page), None, 1).0
}

#[cfg(feature = "native")]
mod native {
    use super::markdown;
    use serde_json::{json, Value};

    fn service(id: u64, category: &str, name: &str, description: &str) -> Value {
        json!({"id":id,"name":name,"description":description,"duration":30,"price":"12.30","category":category,"active":true,"private":false,"type":"service"})
    }

    fn business(groups: Value) -> Value {
        json!({"id":7,"ownerKey":"owner7","url":"https://app.acuityscheduling.com/schedule.php?owner=7","prettyUrl":"https://catalogue.as.me/","includesAdminOnly":false,"isExpired":false,"businessContext":"","appointmentTypeContext":{},"hidePrice":false,"hideDuration":false,"currencyAbbreviation":"USD","showBusinessName":false,"showFullAppointmentDescriptions":false,"name":"Business metadata secret","appointmentTypes":groups,"CLIENT_INFO":{"name":"Customer secret"},"paymentProcessors":[{"key":"Payment secret"}]})
    }

    fn page(value: Value) -> String {
        let json = value.to_string().replace('<', "\\u003c");
        format!("<script>var OWNER_KEY = 'owner7'; var BUSINESS = {json}; var CLIENT_INFO = {{\"name\":\"Customer secret\"}};</script>")
    }

    fn simple() -> Value {
        business(json!({"": [service(1, "", "Public service", "Literal body")]}))
    }

    #[test]
    fn frozen_public_catalogue_retains_services_and_full_declared_descriptions() {
        let html = include_str!("../tests/fixtures/review/live-pages/static/page-97/input.html");
        let md = markdown(html, "https://kailecustoms.as.me/");
        let terms = [
            "### Sewing class",
            "Duration (minutes): 210",
            "Price: USD 350.00",
            "$350 w/out machine included",
            "$450 w/machine included",
            "-threading your needle & bobbin",
            "-the difference between straight & zig zag stitches",
            "-2 yards of fabric",
            "### Pickup",
            "## Bottoms",
            "## Consultations",
            "## Formal/special occasions",
            "## Kids",
            "## Makeup services",
            "## Revamps",
            "## Small services",
            "## Tops",
        ];
        let positions: Vec<_> = terms
            .iter()
            .map(|s| md.find(s).unwrap_or_else(|| panic!("missing {s}")))
            .collect();
        assert!(positions.windows(2).all(|p| p[0] < p[1]));
        assert_eq!(
            md.lines().filter(|line| line.starts_with("### ")).count(),
            34
        );
        assert!(!md.contains("Terms & Conditions"));
        assert!(!md.contains("CLIENT_INFO"));
        assert!(!md.contains("paymentProcessors"));
        assert!(!md.contains("OWNER_KEY"));
    }

    #[test]
    fn source_groups_and_services_remain_ordered_with_literal_multilingual_text() {
        let zebra = serde_json::to_string(&vec![
            service(
                1,
                "Zebra",
                "First",
                "Before <script>literal</script> & π\n  Second line",
            ),
            service(2, "Zebra", "Second", "Body two"),
        ])
        .unwrap();
        let alpha = serde_json::to_string(&vec![service(3, "Alpha", "Third", "最後")]).unwrap();
        let value = business(json!("ORDERED_GROUPS"));
        let groups = format!("{{\"Zebra\":{zebra},\"Alpha\":{alpha}}}");
        let html = page(value).replace("\"ORDERED_GROUPS\"", &groups.replace('<', "\\u003c"));
        let md = markdown(&html, "https://catalogue.as.me/");
        let positions: Vec<_> = [
            "## Zebra",
            "### First",
            "Before <script>literal</script> & π",
            "Second line",
            "### Second",
            "## Alpha",
            "### Third",
            "最後",
        ]
        .iter()
        .map(|s| md.find(s).unwrap())
        .collect();
        assert!(positions.windows(2).all(|p| p[0] < p[1]));
        for term in [
            "Business metadata secret",
            "Customer secret",
            "Payment secret",
        ] {
            assert!(!md.contains(term));
        }
    }

    #[test]
    fn display_flags_hide_only_price_and_duration_without_inventing_business_name() {
        let mut value = simple();
        value["hidePrice"] = json!(true);
        value["hideDuration"] = json!(true);
        value["showBusinessName"] = json!(true);
        let md = markdown(&page(value), "https://catalogue.as.me/");
        assert_eq!(md, "### Public service\n\nLiteral body");
    }

    #[test]
    fn public_state_guards_refuse_the_entire_payload() {
        for key in ["includesAdminOnly", "isExpired"] {
            let mut value = simple();
            value[key] = json!(true);
            assert!(
                markdown(&page(value), "https://catalogue.as.me/").is_empty(),
                "{key}"
            );
        }
        for (key, changed) in [
            ("active", json!(false)),
            ("private", json!(true)),
            ("adminOnly", json!(true)),
            ("type", json!("class")),
        ] {
            let mut value = simple();
            value["appointmentTypes"][""][0][key] = changed;
            assert!(
                markdown(&page(value), "https://catalogue.as.me/").is_empty(),
                "{key}"
            );
        }
    }

    #[test]
    fn selected_schedules_contexts_and_owner_mismatches_refuse() {
        let html = page(simple());
        for url in [
            "https://other.as.me/",
            "https://catalogue.as.me/schedule/other",
            "https://catalogue.as.me/?appointmentType=1",
            "https://catalogue.as.me/?calendarID=1",
            "https://app.acuityscheduling.com/schedule.php?owner=8",
            "https://user@catalogue.as.me/",
            "https://catalogue.as.me/#selection",
        ] {
            assert!(markdown(&html, url).is_empty(), "{url}");
        }
        for (key, changed) in [
            ("businessContext", json!("selected")),
            ("appointmentTypeContext", json!({"id":1})),
            ("ownerKey", json!("other")),
        ] {
            let mut value = simple();
            value[key] = changed;
            assert!(
                markdown(&page(value), "https://catalogue.as.me/").is_empty(),
                "{key}"
            );
        }
        for url in [
            "https://catalogue.as.me/",
            "https://catalogue.as.me/schedule/owner7",
            "https://app.acuityscheduling.com/schedule.php?owner=7",
        ] {
            assert!(markdown(&html, url).contains("### Public service"), "{url}");
        }
    }

    #[test]
    fn declared_base_does_not_reauthorise_a_different_schedule() {
        let html = format!("<base href='https://catalogue.as.me/'>{}", page(simple()));
        assert!(markdown(&html, "https://other.as.me/").is_empty());
    }

    #[test]
    fn literal_declarations_require_top_level_visible_inline_javascript_authority() {
        let valid = page(simple());
        let script = valid
            .strip_prefix("<script>")
            .unwrap()
            .strip_suffix("</script>")
            .unwrap();
        for html in [
            format!("<script>// {script}</script>"),
            format!("<script>/* {script} */</script>"),
            format!("<script>const text = `{script}`;</script>"),
            format!("<script>const text = `prefix ${{`; {script}`}} suffix`;</script>"),
            format!("<script><!-- ; {script}</script>"),
            format!("<script>\n--> ; {script}</script>"),
            format!("<script>function f() {{ {script} }}</script>"),
            format!("<nav>{valid}</nav>"),
            format!("<template>{valid}</template>"),
            format!("<div hidden>{valid}</div>"),
            valid.replace("<script>", "<script src=''>"),
            valid.replace("<script>", "<script src>"),
            valid.replace("<script>", "<script type='application/json'>"),
            valid.replace("var BUSINESS =", "var BUSINESS = makeBusiness("),
        ] {
            assert!(
                markdown(&html, "https://catalogue.as.me/").is_empty(),
                "{html}"
            );
        }
    }

    #[test]
    fn malformed_duplicate_or_mismatched_catalogue_data_refuses() {
        for (key, changed) in [
            ("duration", json!(-1)),
            ("price", json!("12e3")),
            ("category", json!("Wrong")),
            ("name", json!("")),
        ] {
            let mut value = simple();
            value["appointmentTypes"][""][0][key] = changed;
            assert!(
                markdown(&page(value), "https://catalogue.as.me/").is_empty(),
                "{key}"
            );
        }
        let duplicate_ids =
            business(json!({"": [service(1,"","First","Body"),service(1,"","Second","Body")]}));
        assert!(markdown(&page(duplicate_ids), "https://catalogue.as.me/").is_empty());
        let first = serde_json::to_string(&vec![service(1, "", "First", "Body")]).unwrap();
        let second = serde_json::to_string(&vec![service(2, "", "Second", "Body")]).unwrap();
        let duplicate_groups = page(business(json!("GROUPS")))
            .replace("\"GROUPS\"", &format!("{{\"\":{first},\"\":{second}}}"));
        assert!(markdown(&duplicate_groups, "https://catalogue.as.me/").is_empty());
        let duplicate_declaration = page(simple()).replace(
            "</script>",
            &format!("var BUSINESS = {};</script>", simple()),
        );
        assert!(markdown(&duplicate_declaration, "https://catalogue.as.me/").is_empty());
    }

    #[test]
    fn script_group_service_and_output_bounds_refuse_without_partial_body() {
        let huge = format!(
            "<script>{} {}</script>",
            " ".repeat(4 * 1024 * 1024),
            page(simple())
                .strip_prefix("<script>")
                .unwrap()
                .strip_suffix("</script>")
                .unwrap()
        );
        assert!(markdown(&huge, "https://catalogue.as.me/").is_empty());
        let mut groups = serde_json::Map::new();
        for i in 0..129 {
            let category = format!("group{i}");
            groups.insert(
                category.clone(),
                json!([service(i + 1, &category, "Service", "Body")]),
            );
        }
        assert!(markdown(&page(business(json!(groups))), "https://catalogue.as.me/").is_empty());
        let services: Vec<_> = (1..=10_001)
            .map(|id| service(id, "", "Service", "Body"))
            .collect();
        assert!(markdown(
            &page(business(json!({"":services}))),
            "https://catalogue.as.me/"
        )
        .is_empty());
        let amplified: Vec<_> = (1..=64)
            .map(|id| service(id, "", "Service", &"&".repeat(60 * 1024)))
            .collect();
        assert!(markdown(
            &page(business(json!({"":amplified}))),
            "https://catalogue.as.me/"
        )
        .is_empty());
    }
}

#[cfg(not(feature = "native"))]
#[test]
fn booking_catalogue_recovery_is_unavailable_without_native_json() {
    assert!(markdown(
        include_str!("../tests/fixtures/review/live-pages/static/page-97/input.html"),
        "https://kailecustoms.as.me/"
    )
    .is_empty());
}
