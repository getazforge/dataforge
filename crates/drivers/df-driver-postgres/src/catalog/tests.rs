use super::index_elements;

#[test]
fn index_elements_are_what_follows_the_prefix() {
    for (definition, prefix, elements) in [
        (
            "CREATE INDEX i ON s.t USING btree (a DESC) WHERE (a > 0)",
            "CREATE INDEX i ON s.t USING btree ",
            "(a DESC) WHERE (a > 0)",
        ),
        (
            "CREATE UNIQUE INDEX i ON ONLY s.t USING btree (at)",
            "CREATE UNIQUE INDEX i ON ONLY s.t USING btree ",
            "(at)",
        ),
        (
            r#"CREATE INDEX "By ""A""" ON "My Schema"."Order" USING btree ("A b")"#,
            r#"CREATE INDEX "By ""A""" ON "My Schema"."Order" USING btree "#,
            r#"("A b")"#,
        ),
    ] {
        let read = index_elements("i", definition, prefix).map_err(|e| e.message);
        assert_eq!(read, Ok(elements.to_owned()), "{definition}");
    }
}

#[test]
fn a_definition_with_another_prefix_is_refused() {
    for (definition, prefix) in [
        (
            "CREATE INDEX i ON ONLY s.t USING btree (a)",
            "CREATE INDEX i ON s.t USING btree ",
        ),
        (
            r#"CREATE INDEX "I" ON s.t USING btree (a)"#,
            "CREATE INDEX I ON s.t USING btree ",
        ),
        ("", "CREATE INDEX i ON s.t USING btree "),
    ] {
        let message = index_elements("By A", definition, prefix).map_err(|e| e.message);
        assert_eq!(
            message,
            Err(format!(
                "cannot read index `By A`: its definition `{definition}` \
                 does not start with `{prefix}`"
            ))
        );
    }
}
