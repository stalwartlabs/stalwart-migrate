use mapping::{
    Answers, Change, DefaultDomain, Direction, Edition, Instance, JmapId, Level, Mapping,
    ObjectKey, Options, Origin, Outcome, PromptId, SchemaVersion, SecretSource, Singletons,
    SourceObject, ToolQuestions,
};
use serde_json::{Value, json};

fn options() -> Options {
    Options {
        tool_questions: ToolQuestions::Skip,
        singletons: Singletons::AsGiven,
        ..Options::default()
    }
}

fn dropped_values(outcome: &Outcome) -> Vec<(String, Option<Value>)> {
    outcome
        .report
        .entries
        .iter()
        .filter_map(|e| match &e.change {
            Change::Dropped { value, .. } => Some((e.path.to_string(), value.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn secrets_with_a_wrong_shape_are_masked_in_reports() {
    // Secret fields are masked by declared type even when the JSON shape is wrong.
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::singleton("x:BlobStore"),
                value: json!({"@type": "S3", "bucket": "b", "region": {"@type": "UsEast1"},
                              "secretKey": "plaintext-secret"}),
            },
            SourceObject {
                key: ObjectKey::singleton("x:InMemoryStore"),
                value: json!({"@type": "Default", "password": "hunter2", "url": "redis://x"}),
            },
        ]);
    let dropped = dropped_values(&outcome);
    assert!(
        dropped.contains(&("secretKey".into(), Some(json!("****")))),
        "{dropped:?}"
    );
    assert!(
        dropped.contains(&("password".into(), Some(json!("****")))),
        "{dropped:?}"
    );
    assert!(
        dropped.contains(&("url".into(), Some(json!("redis://x")))),
        "{dropped:?}"
    );
    let text: String = outcome
        .report
        .entries
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        !text.contains("plaintext-secret") && !text.contains("hunter2"),
        "{text}"
    );
}

// A v1-only property dropped on rollback is masked by its v1 type, not by its name: booleans and enums named like tokens stay readable, secrets stay hidden.
#[test]
fn reverse_drops_are_masked_by_the_source_type() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Reverse, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::singleton("x:SystemSettings"),
                value: json!({"includeSecrets": true}),
            },
            SourceObject {
                key: ObjectKey::with_id("x:HttpLookup", 1),
                value: json!({"namespace": "n", "url": "https://example.org/{key}", "enable": false,
                              "httpAuth": {"@type": "Basic", "username": "u", "secret": "hunter2"}}),
            },
        ]);
    let dropped = dropped_values(&outcome);
    assert!(
        dropped.contains(&("includeSecrets".into(), Some(json!(true)))),
        "{dropped:?}"
    );
    let auth = dropped
        .iter()
        .find(|(path, _)| path == "httpAuth")
        .and_then(|(_, value)| value.clone())
        .expect("httpAuth dropped");
    assert_eq!(auth["secret"], json!("****"), "{dropped:?}");
    assert_eq!(auth["username"], json!("u"), "{dropped:?}");
}

// Rolling an OpenAI model back to the flat v0.16 AiModel reports every v1-only setting it cannot keep, unmasked unless the v1 type is secret.
#[test]
fn reverse_ai_models_report_what_v016_cannot_hold() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Reverse, &answers, options())
        .convert_all(vec![SourceObject {
            key: ObjectKey::with_id("x:AiModel", 1),
            value: json!({"@type": "OpenAi", "name": "m", "model": "gpt", "url": "https://api.openai.com/v1",
                          "logprobs": false, "maxOutputTokens": 4096, "extraParameters": null,
                          "apiKey": {"@type": "Value", "secret": "k"}}),
        }]);
    let dropped = dropped_values(&outcome);
    assert!(
        dropped.contains(&("logprobs".into(), Some(json!(false)))),
        "{dropped:?}"
    );
    assert!(
        dropped.contains(&("maxOutputTokens".into(), Some(json!(4096)))),
        "{dropped:?}"
    );
    assert!(
        !dropped
            .iter()
            .any(|(path, _)| path == "extraParameters" || path == "apiKey"),
        "{dropped:?}"
    );

    let outcome = mapping
        .session(Direction::Reverse, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::with_id("x:AiModel", 2),
                value: json!({"@type": "OpenAi", "name": "env", "model": "gpt", "profile": "Azure",
                              "url": "https://r.openai.azure.com/openai/deployments/d",
                              "apiKey": {"@type": "EnvironmentVariable", "variableName": "AZURE_KEY"}}),
            },
            SourceObject {
                key: ObjectKey::with_id("x:AiModel", 3),
                value: json!({"@type": "OpenAi", "name": "key", "model": "gpt", "profile": "Azure",
                              "url": "https://r.openai.azure.com/openai/deployments/d",
                              "httpHeaders": {"api-key": "old"},
                              "apiKey": {"@type": "Value", "secret": "az"}}),
            },
            SourceObject {
                key: ObjectKey::with_id("x:AiModel", 4),
                value: json!({"@type": "OpenAi", "name": "query", "model": "gpt", "profile": "Azure",
                              "url": "https://r.openai.azure.com/openai/deployments/d?api-version=2024-02-01",
                              "httpHeaders": {"Api-Key": "old"},
                              "apiKey": {"@type": "Value", "secret": "az"}}),
            },
            SourceObject {
                key: ObjectKey::with_id("x:AiModel", 5),
                value: json!({"@type": "OpenAi", "name": "empty", "model": "gpt", "profile": "Azure",
                              "url": "http://vllm:8000",
                              "apiKey": {"@type": "Value", "secret": ""}}),
            },
        ]);
    let rows = |id: &str| -> Vec<(String, &'static str)> {
        outcome
            .report
            .entries
            .iter()
            .filter(|e| e.key.to_string() == format!("x:AiModel/{id}"))
            .map(|e| {
                let kind = match &e.change {
                    Change::Dropped { .. } => "dropped",
                    Change::Transformed { .. } => "transformed",
                    _ => "other",
                };
                (e.path.to_string(), kind)
            })
            .collect()
    };
    let env = rows("c");
    assert!(env.contains(&("profile".into(), "dropped")), "{env:?}");
    assert!(env.contains(&("url".into(), "transformed")), "{env:?}");
    let key = rows("d");
    assert!(!key.contains(&("profile".into(), "dropped")), "{key:?}");
    assert!(
        key.contains(&("httpHeaders/api-key".into(), "dropped")),
        "{key:?}"
    );
    assert!(key.contains(&("apiKey".into(), "transformed")), "{key:?}");
    let converted = |id: &str| {
        outcome
            .objects
            .iter()
            .find(|o| o.key.to_string() == format!("x:AiModel/{id}"))
            .map(|o| o.value.clone())
            .expect("converted model")
    };
    assert_eq!(converted("d")["httpHeaders"]["api-key"], json!("az"));
    let query = rows("e");
    assert!(
        query.contains(&("httpHeaders/Api-Key".into(), "dropped")),
        "{query:?}"
    );
    assert_eq!(converted("e")["httpHeaders"], json!({"api-key": "az"}));
    assert_eq!(
        converted("e")["url"],
        json!(
            "https://r.openai.azure.com/openai/deployments/d/chat/completions?api-version=2024-02-01"
        )
    );
    let empty = rows("f");
    assert!(empty.contains(&("profile".into(), "dropped")), "{empty:?}");
    assert!(
        !empty.contains(&("apiKey".into(), "transformed")),
        "{empty:?}"
    );
    assert_eq!(
        converted("f")["httpAuth"],
        json!({"@type": "Unauthenticated"})
    );
    assert!(converted("f").get("httpHeaders").is_none());
    assert_eq!(
        converted("f")["url"],
        json!("http://vllm:8000/v1/chat/completions")
    );
}

#[test]
fn reverse_direction_never_prompts_for_defaults() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Reverse, &answers, options())
        .convert_all(vec![SourceObject {
            key: ObjectKey::singleton("x:Cache"),
            value: json!({"messages": 335544320}),
        }]);
    assert!(outcome.report.questions.is_empty());
    assert!(outcome.is_complete());
    assert_eq!(outcome.objects[0].value, json!({}));
}

fn encryption_answers() -> Answers {
    Answers::parse("version = 1\n[global.encryption_at_rest]\nheader_protection = \"none\"\n")
        .expect("answers")
}

#[test]
fn cycles_are_split_into_deferred_updates() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = encryption_answers();
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::parse("x:PublicKey/d").expect("key"),
                value: json!({"accountId": "c", "key": "k"}),
            },
            SourceObject {
                key: ObjectKey::parse("x:Account/c").expect("key"),
                value: json!({"@type": "User", "name": "u", "emailAddress": "u@example.com", "domainId": "a",
                              "encryptionAtRest": {"@type": "Aes128", "publicKey": "d"}}),
            },
            SourceObject {
                key: ObjectKey::parse("x:Domain/a").expect("key"),
                value: json!({"name": "example.com"}),
            },
        ]);
    let order: Vec<String> = outcome.objects.iter().map(|o| o.key.to_string()).collect();
    assert_eq!(order, ["x:Domain/a", "x:Account/c", "x:PublicKey/d"]);
    assert_eq!(
        outcome.objects[1].value["encryptionAtRest"],
        json!({"@type": "Disabled"})
    );
    let [deferred] = outcome.deferred.as_slice() else {
        panic!("expected one deferred update: {:?}", outcome.deferred);
    };
    assert_eq!(deferred.key.to_string(), "x:Account/c");
    assert_eq!(
        deferred.properties.get("encryptionAtRest"),
        Some(&json!({"@type": "Enabled", "publicKey": "d", "headerProtection": "none"}))
    );
    assert!(outcome.is_complete());
}

#[test]
fn cycle_break_never_picks_an_object_that_only_depends_on_the_cycle() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = encryption_answers();
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::parse("x:Account/b").expect("key"),
                value: json!({"@type": "User", "name": "member", "emailAddress": "m@example.com", "domainId": "a",
                              "memberGroupIds": {"c": true}}),
            },
            SourceObject {
                key: ObjectKey::parse("x:PublicKey/d").expect("key"),
                value: json!({"accountId": "c", "key": "k"}),
            },
            SourceObject {
                key: ObjectKey::parse("x:Account/c").expect("key"),
                value: json!({"@type": "User", "name": "u", "emailAddress": "u@example.com", "domainId": "a",
                              "encryptionAtRest": {"@type": "Aes128", "publicKey": "d"}}),
            },
            SourceObject {
                key: ObjectKey::parse("x:Domain/a").expect("key"),
                value: json!({"name": "example.com"}),
            },
        ]);
    let keys: Vec<String> = outcome.deferred.iter().map(|d| d.key.to_string()).collect();
    assert_eq!(keys, ["x:Account/c"]);
    let member = outcome
        .objects
        .iter()
        .find(|o| o.key.to_string() == "x:Account/b")
        .expect("member written");
    assert_eq!(member.value["memberGroupIds"], json!({"c": true}));
    let order: Vec<String> = outcome.objects.iter().map(|o| o.key.to_string()).collect();
    let position = |key: &str| order.iter().position(|k| k == key).expect("written");
    assert!(
        position("x:Account/c") < position("x:Account/b"),
        "{order:?}"
    );
    assert!(outcome.is_complete());
}

#[test]
fn values_under_secret_properties_are_masked_whatever_their_key() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![SourceObject {
            key: ObjectKey::parse("x:Directory/b").expect("key"),
            value: json!({"@type": "Ldap", "url": "ldap://x", "baseDn": "dc=x",
                          "bindSecret": {"@type": "Value", "value": "hunter2"}}),
        }]);
    let text: String = outcome
        .report
        .entries
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(!text.contains("hunter2"), "{text}");
    assert!(text.contains("bindSecret/value"), "{text}");
}

#[test]
fn delete_plan_breaks_cycles_before_deleting() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let session = mapping.session(Direction::Forward, &answers, options());
    let target = |key: &str, value: Value| mapping::TargetObject {
        source: ObjectKey::parse(key).expect("key"),
        key: ObjectKey::parse(key).expect("key"),
        value,
    };
    let plan = session.delete_plan(vec![
        target("x:Domain/b", json!({"name": "example.com"})),
        target(
            "x:Account/c",
            json!({"@type": "User", "name": "u", "domainId": "b",
                   "encryptionAtRest": {"@type": "Enabled", "publicKey": "d"}}),
        ),
        target("x:PublicKey/d", json!({"accountId": "c", "key": "k"})),
    ]);
    let order: Vec<String> = plan.order.iter().map(ToString::to_string).collect();
    assert_eq!(order, ["x:PublicKey/d", "x:Account/c", "x:Domain/b"]);
    let [update] = plan.updates.as_slice() else {
        panic!("expected one pre-delete update: {:?}", plan.updates);
    };
    assert_eq!(update.key.to_string(), "x:Account/c");
    assert_eq!(
        update.properties.get("encryptionAtRest"),
        Some(&json!({"@type": "Disabled"}))
    );
}

#[test]
fn disabled_domains_are_an_operator_decision() {
    // One question names every disabled domain, its stored answer covers domains disabled later, and no disabled domain means no question.
    let mapping = Mapping::embedded().expect("mapping");
    let domain = |key: &str, value: Value| SourceObject {
        key: ObjectKey::parse(key).expect("key"),
        value,
    };
    let active = || {
        vec![
            domain(
                "x:Domain/b",
                json!({"name": "example.org", "isEnabled": true}),
            ),
            domain("x:Domain/c", json!({"name": "example.com"})),
        ]
    };
    let disabled = |names: &[(&str, &str)]| {
        let mut inputs = active();
        inputs.extend(
            names
                .iter()
                .map(|(key, name)| domain(key, json!({"name": name, "isEnabled": false}))),
        );
        inputs
    };
    let empty = Answers::default();
    let none = mapping
        .session(Direction::Forward, &empty, options())
        .convert_all(active());
    assert!(none.report.questions.is_empty());
    assert!(none.report.entries.is_empty());

    let asked = mapping
        .session(Direction::Forward, &empty, options())
        .convert_all(disabled(&[
            ("x:Domain/d", "one.example"),
            ("x:Domain/e", "two.example"),
        ]));
    assert!(!asked.is_complete());
    let question = match asked.report.questions.as_slice() {
        [question] => question,
        questions => panic!("{questions:?}"),
    };
    assert_eq!(question.prompt, PromptId::DisabledDomains);
    assert_eq!(
        question.context,
        [(
            "disabledDomains".into(),
            json!(["one.example", "two.example"])
        )]
    );

    for (action, enabled) in [("enable", true), ("keep", false)] {
        let answers = Answers::parse(&format!(
            "version = 1\n[global.disabled_domains]\naction = \"{action}\"\n"
        ))
        .expect("answers");
        let outcome = mapping
            .session(Direction::Forward, &answers, options())
            .convert_all(disabled(&[
                ("x:Domain/d", "one.example"),
                ("x:Domain/f", "later.example"),
            ]));
        assert!(outcome.is_complete());
        assert_eq!(
            outcome.report.entries.len(),
            2,
            "{:?}",
            outcome.report.entries
        );
        for key in ["x:Domain/d", "x:Domain/f"] {
            let key = ObjectKey::parse(key).expect("key");
            let object = outcome
                .objects
                .iter()
                .find(|o| o.key == key)
                .expect("domain");
            assert_eq!(object.value["enable"], json!(enabled), "{action}: {key}");
        }
    }
}

#[test]
fn a_default_domain_is_asked_for_names_without_one() {
    // Only a v0.15 source with such names raises the question, which proposes the domain most accounts use.
    let mapping = Mapping::embedded().expect("mapping");
    let origin = |default_domain| Options {
        origin: Origin::V015 { default_domain },
        ..options()
    };
    let bare = || {
        origin(Some(DefaultDomain {
            names: vec!["alice".into(), "bob".into()],
            suggested: Some("example.org".into()),
        }))
    };
    let empty = Answers::default();
    for options in [options(), origin(None)] {
        let outcome = mapping
            .session(Direction::Forward, &empty, options)
            .convert_all(Vec::new());
        assert!(outcome.report.questions.is_empty());
    }
    let asked = mapping
        .session(Direction::Forward, &empty, bare())
        .convert_all(Vec::new());
    assert!(!asked.is_complete());
    let [question] = asked.report.questions.as_slice() else {
        panic!("{:?}", asked.report.questions);
    };
    assert_eq!(question.prompt, PromptId::DefaultDomain);
    assert_eq!(question.defaults.str("domain"), Some("example.org"));
    assert_eq!(
        question.context,
        [("namesWithoutDomain".into(), json!(["alice", "bob"]))]
    );
    let answers =
        Answers::parse("version = 1\n[global.default_domain]\ndomain = \"example.net\"\n")
            .expect("answers");
    let answered = mapping
        .session(Direction::Forward, &answers, bare())
        .convert_all(Vec::new());
    assert!(answered.is_complete());
}

#[test]
fn v015_roles_get_no_additional_permissions() {
    // A custom v0.15 role keeps the exact permissions it had, while v0.16 roles that allow sign-in get those v1 needs for it.
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let permissions = |origin| {
        let outcome = mapping
            .session(
                Direction::Forward,
                &answers,
                Options {
                    origin,
                    ..options()
                },
            )
            .convert_all(vec![SourceObject {
                key: ObjectKey::parse("x:Role/b").expect("key"),
                value: json!({"description": "helpdesk", "enabledPermissions": {"authenticate": true}}),
            }]);
        let [role] = outcome.objects.as_slice() else {
            panic!("{:?}", outcome.objects);
        };
        role.value["enabledPermissions"]
            .as_object()
            .expect("permissions")
            .len()
    };
    let v015 = permissions(Origin::V015 {
        default_domain: None,
    });
    assert_eq!(v015, 1);
    assert!(permissions(Origin::V016) > v015);
}

#[test]
fn counter_reads_are_an_operator_decision() {
    let mapping = Mapping::embedded().expect("mapping");
    let source = || {
        vec![SourceObject {
            key: ObjectKey::parse("x:SpamRule/b").expect("key"),
            value: json!({"@type": "Any", "name": "r", "enable": true, "priority": 1,
                          "condition": {"match": {}, "else": "counter_get('s', 'k') > 1"}}),
        }]
    };
    let empty = Answers::default();
    let outcome = mapping
        .session(Direction::Forward, &empty, options())
        .convert_all(source());
    assert!(outcome.objects[0].value.get("condition").is_none());
    assert_eq!(outcome.report.unanswered().count(), 1);
    let answers = Answers::parse(
        "version = 1\n[instance.counter_read.\"x:SpamRule/b\"]\naction = \"rewrite\"\n",
    )
    .expect("parse");
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(source());
    assert_eq!(
        outcome.objects[0].value["condition"]["else"],
        json!("key_incr('s', 'k', 0) > 1")
    );
    assert!(
        outcome
            .report
            .entries
            .iter()
            .any(|e| e.level() == mapping::Level::Warning)
    );
}

// Renamed objects map in both directions, with or without the x: prefix; others keep their name.
#[test]
fn target_object_follows_renames_in_both_directions() {
    let mapping = Mapping::embedded().expect("mapping");
    for (direction, input, expected) in [
        (Direction::Forward, "SpamLlm", "x:SpamAi"),
        (Direction::Forward, "x:SpamLlm", "x:SpamAi"),
        (Direction::Reverse, "x:SpamAi", "x:SpamLlm"),
        (Direction::Reverse, "SpamAi", "x:SpamLlm"),
        (Direction::Forward, "Domain", "x:Domain"),
        (Direction::Reverse, "x:Domain", "x:Domain"),
    ] {
        assert_eq!(
            &*mapping.target_object(direction, input),
            expected,
            "{direction:?} {input}"
        );
    }
}

#[test]
fn references_follow_nested_objects_and_resolve_ids() {
    // An account's domain and its encryption key are both found, in either schema version.
    let mapping = Mapping::embedded().expect("mapping");
    for (version, variant) in [
        (SchemaVersion::V016, "Aes256"),
        (SchemaVersion::V1, "Enabled"),
    ] {
        let account = json!({
            "@type": "User",
            "name": "alice",
            "domainId": "b",
            "encryptionAtRest": {"@type": variant, "publicKey": "d", "encryptOnAppend": true}
        });
        for object in ["Account", "x:Account"] {
            assert_eq!(
                mapping.references(version, object, &account),
                vec![("x:Domain", 1), ("x:PublicKey", 3)],
                "{version:?} {object}"
            );
        }
    }
}

#[test]
fn reference_fields_list_nested_paths() {
    // The schema walk reaches references inside union variants and top-level ids.
    let mapping = Mapping::embedded().expect("mapping");
    for version in [SchemaVersion::V016, SchemaVersion::V1] {
        let fields = mapping.reference_fields(version);
        for (object, path) in [
            ("x:Account", "encryptionAtRest/publicKey"),
            ("x:Account", "domainId"),
            ("x:PublicKey", "accountId"),
        ] {
            assert!(
                fields.iter().any(|(o, p)| &**o == object && &**p == path),
                "{version:?}: {object} {path} missing"
            );
        }
    }
}

#[test]
fn write_plan_splits_a_cycle_of_target_objects_without_converting() {
    // v0.16 Account and PublicKey referring to each other: one placeholder write plus one deferred patch, nothing converted.
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let target = |key: &str, value: Value| mapping::TargetObject {
        source: ObjectKey::parse(key).expect("key"),
        key: ObjectKey::parse(key).expect("key"),
        value,
    };
    let account = json!({"@type": "User", "name": "erin", "domainId": "z",
                         "encryptionAtRest": {"@type": "Aes256", "publicKey": "d", "encryptOnAppend": true, "allowSpamTraining": false}});
    let key = json!({"accountId": "c", "description": "erin", "key": "k"});
    let outcome = mapping
        .session(Direction::Reverse, &answers, options())
        .write_plan(vec![
            target("x:PublicKey/d", key.clone()),
            target("x:Account/c", account.clone()),
        ]);
    let order: Vec<String> = outcome.objects.iter().map(|o| o.key.to_string()).collect();
    assert_eq!(order, ["x:Account/c", "x:PublicKey/d"]);
    assert_eq!(
        outcome.objects[0].value["encryptionAtRest"],
        json!({"@type": "Disabled"})
    );
    assert_eq!(outcome.objects[0].value["domainId"], json!("z"));
    assert_eq!(outcome.objects[1].value, key);
    assert_eq!(outcome.deferred.len(), 1);
    assert_eq!(outcome.deferred[0].key.to_string(), "x:Account/c");
    assert_eq!(
        outcome.deferred[0].properties.get("encryptionAtRest"),
        account.get("encryptionAtRest")
    );
    assert!(outcome.report.errors().next().is_none());
}

// Colliding EventTracingLevel objects merge into the lowest id at the most verbose level, and every merged source is reported with its event and level.
#[test]
fn event_tracing_levels_merge_at_the_most_verbose_level() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::parse("x:EventTracingLevel/c").expect("key"),
                value: json!({"event": "arc.invalid-cv", "level": "trace"}),
            },
            SourceObject {
                key: ObjectKey::parse("x:EventTracingLevel/b").expect("key"),
                value: json!({"event": "arc.chain-too-long", "level": "error"}),
            },
        ]);
    let [kept] = outcome.objects.as_slice() else {
        panic!("expected one object: {:?}", outcome.objects);
    };
    assert_eq!(kept.source.to_string(), "x:EventTracingLevel/b");
    assert_eq!(kept.value["level"], json!("trace"));
    let text: Vec<String> = outcome
        .report
        .entries
        .iter()
        .map(ToString::to_string)
        .collect();
    assert!(
        text.iter().any(|t| t.contains("x:EventTracingLevel/c")
            && t.contains("merged into x:EventTracingLevel/b")
            && t.contains("\"arc.invalid-cv\" at level trace")),
        "{text:?}"
    );
    assert!(
        text.iter().any(|t| t.contains("key_merge")
            && t.contains("level trace")
            && t.contains("\"arc.chain-too-long\" at level error")),
        "{text:?}"
    );
}

#[test]
fn tenant_domains_get_a_copy_of_a_global_provider() {
    // A tenant domain using a global ACME provider points at a copy in its tenant; another tenant's provider falls back to manual certificates; its own is kept.
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let provider = |id: u64, tenant: Option<&str>| {
        let mut value = json!({
            "directory": "https://acme.example.org/directory",
            "challengeType": "TlsAlpn01",
            "contact": {"postmaster@example.org": true},
            "accountUri": "https://acme.example.org/acct/42",
            "accountKey": "key",
        });
        if let Some(tenant) = tenant {
            value["memberTenantId"] = tenant.into();
        }
        SourceObject {
            key: ObjectKey::with_id("x:AcmeProvider", id),
            value,
        }
    };
    let domain = |id: u64, provider: &str| SourceObject {
        key: ObjectKey::with_id("x:Domain", id),
        value: json!({
            "name": format!("d{id}.example.org"),
            "memberTenantId": "b",
            "certificateManagement": {"@type": "Automatic", "acmeProviderId": provider},
        }),
    };
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            SourceObject {
                key: ObjectKey::with_id("x:Tenant", 1),
                value: json!({"name": "first"}),
            },
            SourceObject {
                key: ObjectKey::with_id("x:Tenant", 2),
                value: json!({"name": "second"}),
            },
            provider(10, None),
            provider(11, Some("b")),
            provider(12, Some("c")),
            domain(20, "k"),
            domain(21, "l"),
            domain(22, "m"),
            domain(23, "k"),
        ]);
    assert!(outcome.is_complete(), "{:?}", outcome.report.entries);
    let management = |id: u64| {
        outcome
            .objects
            .iter()
            .find(|o| o.key == ObjectKey::with_id("x:Domain", id))
            .map(|o| o.value["certificateManagement"].clone())
    };
    let copies: Vec<_> = outcome
        .objects
        .iter()
        .filter(|o| &*o.key.object == "x:AcmeProvider" && o.value["memberTenantId"] == "b")
        .filter(|o| o.key != ObjectKey::with_id("x:AcmeProvider", 11))
        .collect();
    let [copy] = copies.as_slice() else {
        panic!("one copy expected: {:?}", outcome.objects);
    };
    let Instance::Id(copy_id) = copy.key.instance else {
        panic!("copy without an id");
    };
    assert!(copy_id >= 1 << 62, "{copy_id}");
    assert_eq!(copy.source, copy.key);
    assert_eq!(copy.value["accountKey"], "key");
    assert!(
        copy.value["description"]
            .as_str()
            .is_some_and(|d| d.ends_with(" (first)")),
        "{:?}",
        copy.value
    );
    let original = outcome
        .objects
        .iter()
        .find(|o| o.key == ObjectKey::with_id("x:AcmeProvider", 10))
        .expect("original provider");
    assert!(original.value.get("memberTenantId").is_none());
    let copy_ref = JmapId(copy_id).to_string();
    for id in [20, 23] {
        assert_eq!(
            management(id),
            Some(json!({"@type": "Automatic", "acmeProviderId": copy_ref}))
        );
    }
    let position = |key: &ObjectKey| outcome.objects.iter().position(|o| o.key == *key);
    assert!(position(&copy.key) < position(&ObjectKey::with_id("x:Domain", 20)));
    assert_eq!(
        management(21),
        Some(json!({"@type": "Automatic", "acmeProviderId": "l"}))
    );
    assert_eq!(management(22), Some(json!({"@type": "Manual"})));
    let outside: Vec<&ObjectKey> = outcome
        .report
        .entries
        .iter()
        .filter_map(|e| match &e.change {
            Change::ReferenceOutsideTenant { target } => Some(target),
            _ => None,
        })
        .collect();
    assert_eq!(
        outside,
        [&ObjectKey::with_id("x:AcmeProvider", 12)],
        "{:?}",
        outcome.report.entries
    );
}

// An account or DKIM key whose domain is in another tenant cannot be written to v1, so prepare reports it as an error.
#[test]
fn references_to_a_domain_in_another_tenant_are_errors() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let object = |object: &str, id: u64, value: Value| SourceObject {
        key: ObjectKey::with_id(object, id),
        value,
    };
    let dkim = |domain: &str| {
        json!({"@type": "Dkim1RsaSha256", "domainId": domain, "selector": "s1", "publicKey": "x",
               "privateKey": {"@type": "Text", "secret": "y"}, "memberTenantId": "b"})
    };
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(vec![
            object("x:Tenant", 1, json!({"name": "first"})),
            object("x:Tenant", 2, json!({"name": "second"})),
            object("x:Domain", 5, json!({"name": "a.example.org"})),
            object(
                "x:Domain",
                6,
                json!({"name": "b.example.org", "memberTenantId": "c"}),
            ),
            object(
                "x:Domain",
                10,
                json!({"name": "c.example.org", "memberTenantId": "b"}),
            ),
            object(
                "x:Account",
                7,
                json!({"@type": "User", "name": "jane", "domainId": "f", "memberTenantId": "b"}),
            ),
            object(
                "x:Account",
                8,
                json!({"@type": "User", "name": "john", "domainId": "k", "memberTenantId": "b"}),
            ),
            object("x:DkimSignature", 20, dkim("g")),
            object("x:DkimSignature", 21, dkim("k")),
        ]);
    let tenant = |id| ObjectKey::with_id("x:Tenant", id);
    let mismatches: Vec<_> = outcome
        .report
        .entries
        .iter()
        .map(|e| (e.key.clone(), e.path.to_string(), e.change.clone()))
        .collect();
    assert_eq!(
        mismatches,
        [
            (
                ObjectKey::with_id("x:Account", 7),
                "domainId".to_string(),
                Change::TenantMismatch {
                    target: ObjectKey::with_id("x:Domain", 5),
                    tenant: tenant(1),
                    target_tenant: None,
                }
            ),
            (
                ObjectKey::with_id("x:DkimSignature", 20),
                "domainId".to_string(),
                Change::TenantMismatch {
                    target: ObjectKey::with_id("x:Domain", 6),
                    tenant: tenant(1),
                    target_tenant: Some(tenant(2)),
                }
            ),
        ]
    );
    assert!(!outcome.is_complete());
    let text = outcome.report.entries[0].to_string();
    assert!(
        text.contains("x:Domain/f, which is not in any tenant, while this object is in x:Tenant/b"),
        "{text}"
    );
}

#[test]
fn tenant_objects_with_external_secrets_are_reported() {
    // v1 refuses secrets read from a file or an environment variable on objects of a tenant, also on the copy a tenant gets of a global DNS server.
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let object = |object: &str, id: u64, value: Value| SourceObject {
        key: ObjectKey::with_id(object, id),
        value,
    };
    let dns = |key: Value, tenant: Option<&str>| {
        let mut value = json!({
            "@type": "Tsig", "description": "dns", "host": "192.0.2.1", "port": 53,
            "keyName": "k", "key": key, "tsigAlgorithm": "hmac-sha512", "protocol": "udp",
        });
        if let Some(tenant) = tenant {
            value["memberTenantId"] = tenant.into();
        }
        value
    };
    let env = || json!({"@type": "EnvironmentVariable", "variableName": "TSIG_KEY"});
    let inputs = || {
        vec![
            object("x:Tenant", 1, json!({"name": "first"})),
            object("x:DnsServer", 10, dns(env(), Some("b"))),
            object("x:DnsServer", 11, dns(env(), None)),
            object("x:DnsServer", 12, dns(env(), None)),
            object(
                "x:DnsServer",
                13,
                dns(json!({"@type": "Value", "secret": "s"}), Some("b")),
            ),
            object(
                "x:Domain",
                20,
                json!({"name": "a.example.org", "memberTenantId": "b",
                       "dnsManagement": {"@type": "Automatic", "dnsServerId": "l"}}),
            ),
            object(
                "x:DkimSignature",
                21,
                json!({"@type": "Dkim1RsaSha256", "domainId": "u", "selector": "s1", "publicKey": "x",
                       "privateKey": {"@type": "File", "filePath": "/k.pem"}, "memberTenantId": "b"}),
            ),
        ]
    };
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(inputs());
    let mut errors: Vec<_> = outcome
        .report
        .errors()
        .map(|e| (e.key.clone(), e.path.to_string(), e.change.clone()))
        .collect();
    errors.sort_by(|a, b| a.0.cmp(&b.0));
    let secret = |source, is_copy| Change::TenantSecret {
        source,
        tenant: ObjectKey::with_id("x:Tenant", 1),
        is_copy,
    };
    assert_eq!(
        errors,
        [
            (
                ObjectKey::with_id("x:DkimSignature", 21),
                "privateKey".to_string(),
                secret(SecretSource::File, false)
            ),
            (
                ObjectKey::with_id("x:DnsServer", 10),
                "key".to_string(),
                secret(SecretSource::EnvironmentVariable, false)
            ),
            (
                ObjectKey::with_id("x:DnsServer", 11),
                "key".to_string(),
                secret(SecretSource::EnvironmentVariable, true)
            ),
        ]
    );
    assert!(!outcome.is_complete());

    let oss = mapping
        .session(
            Direction::Forward,
            &answers,
            Options {
                edition: Edition::Oss,
                ..options()
            },
        )
        .convert_all(inputs());
    assert_eq!(oss.report.errors().count(), 0, "{:?}", oss.report.entries);
}

fn tenant_objects() -> Vec<SourceObject> {
    let object = |object: &str, id: u64, value: Value| SourceObject {
        key: ObjectKey::with_id(object, id),
        value,
    };
    let role = |id: u64, tenant: Option<&str>, parents: Value, permissions: Value| {
        let mut value = json!({
            "description": format!("role {id}"),
            "roleIds": parents,
            "enabledPermissions": permissions,
        });
        if let Some(tenant) = tenant {
            value["memberTenantId"] = tenant.into();
        }
        object("x:Role", id, value)
    };
    let account = |id: u64, tenant: Option<&str>, roles: Value, permissions: Value| {
        let mut value = json!({
            "@type": "User", "name": format!("u{id}"), "domainId": if tenant.is_some() { "f" } else { "g" },
            "roles": roles, "permissions": permissions,
        });
        if let Some(tenant) = tenant {
            value["memberTenantId"] = tenant.into();
        }
        object("x:Account", id, value)
    };
    let custom = |ids: Value| json!({"@type": "Custom", "roleIds": ids});
    let inherit = || json!({"@type": "Inherit"});
    let mail = || json!({"authenticate": true, "imapAuthenticate": true, "emailSend": true});
    vec![
        SourceObject {
            key: ObjectKey::singleton("x:Authentication"),
            value: json!({
                "defaultUserRoleIds": {"k": true},
                "defaultGroupRoleIds": {"k": true},
                "defaultTenantRoleIds": {"k": true, "l": true},
                "defaultAdminRoleIds": {"k": true, "m": true},
            }),
        },
        object("x:Tenant", 1, json!({"name": "first"})),
        object(
            "x:Tenant",
            2,
            json!({"name": "second", "permissions": {"@type": "Merge",
                "enabledPermissions": {}, "disabledPermissions": {"imapAuthenticate": true}}}),
        ),
        object(
            "x:Domain",
            5,
            json!({"name": "a.example.org", "memberTenantId": "b"}),
        ),
        object("x:Domain", 6, json!({"name": "b.example.org"})),
        role(10, None, json!({}), mail()),
        role(
            11,
            None,
            json!({}),
            json!({"sysAccountGet": true, "sysAccountUpdate": true}),
        ),
        role(
            12,
            None,
            json!({}),
            json!({"sysAccountGet": true, "impersonate": true}),
        ),
        role(
            13,
            None,
            json!({"m": true, "k": true}),
            json!({"emailSend": true}),
        ),
        role(
            14,
            Some("b"),
            json!({"n": true}),
            json!({"sieveAuthenticate": true}),
        ),
        account(20, Some("b"), json!({"@type": "Admin"}), inherit()),
        account(
            21,
            Some("b"),
            custom(json!({"m": true, "k": true})),
            inherit(),
        ),
        account(22, Some("b"), custom(json!({"o": true})), inherit()),
        account(
            23,
            Some("b"),
            custom(json!({"k": true, "n": true})),
            inherit(),
        ),
        account(24, None, json!({"@type": "Admin"}), inherit()),
        account(25, None, custom(json!({"m": true})), inherit()),
        account(26, Some("b"), json!({"@type": "User"}), inherit()),
    ]
}

fn converted<'o>(outcome: &'o Outcome, object: &str, id: u64) -> &'o Value {
    let key = ObjectKey::with_id(object, id);
    &outcome
        .objects
        .iter()
        .find(|o| o.key == key)
        .unwrap_or_else(|| panic!("{key} missing"))
        .value
}

fn parents(value: &Value) -> Vec<u64> {
    value["roleIds"]
        .as_object()
        .expect("role ids")
        .keys()
        .map(|id| JmapId::parse(id).expect("role id").0)
        .collect()
}

// Without tenants, v1 would give a tenant administrator the whole server, so it becomes a user and keeps no right beyond its own mailbox.
#[test]
fn tenant_rights_do_not_widen_on_the_open_source_edition() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let mut objects = tenant_objects();
    for object in &mut objects {
        if object.key == ObjectKey::with_id("x:Account", 26) {
            object.value["memberTenantId"] = "c".into();
        }
    }
    let outcome = mapping
        .session(
            Direction::Forward,
            &answers,
            Options {
                edition: Edition::Oss,
                ..options()
            },
        )
        .convert_all(objects);
    let account = |id| converted(&outcome, "x:Account", id);
    assert_eq!(account(20)["roles"], json!({"@type": "User"}));
    assert_eq!(account(24)["roles"], json!({"@type": "Admin"}));
    for id in [20, 24, 25] {
        assert_ne!(account(id)["permissions"]["@type"], "Merge", "{id}");
    }
    for id in [21, 23] {
        let permissions = &account(id)["permissions"];
        assert_eq!(permissions["@type"], "Merge", "{permissions}");
        let denied = &permissions["disabledPermissions"];
        assert_eq!(denied["sysAccountGet"], true, "{denied}");
        assert_eq!(denied["impersonate"], true, "{denied}");
        assert!(denied.get("emailSend").is_none(), "{denied}");
    }
    assert_eq!(
        account(26)["permissions"]["disabledPermissions"],
        json!({"imapAuthenticate": true})
    );
    let warned = |text: &str| {
        outcome
            .report
            .entries
            .iter()
            .any(|e| e.level() == Level::Warning && e.to_string().contains(text))
    };
    assert!(warned("u20@a.example.org administered a tenant"));
    assert!(warned("u21@a.example.org belonged to a tenant"));
    assert!(!warned("u24@"));
}

// v1 rejects a reference to a role outside the tenant, so each tenant gets one copy of such a role and its parents, without system-level permissions.
#[test]
fn tenants_get_copies_of_the_roles_they_use_from_outside() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let convert = |objects| {
        let outcome = mapping
            .session(Direction::Forward, &answers, options())
            .convert_all(objects);
        assert!(outcome.is_complete(), "{:?}", outcome.report.entries);
        outcome
    };
    let outcome = convert(tenant_objects());
    let copies: Vec<(u64, &Value)> = outcome
        .objects
        .iter()
        .filter(|o| &*o.key.object == "x:Role" && o.value["memberTenantId"] == "b")
        .filter_map(|o| match o.key.instance {
            Instance::Id(id) if id != 14 => Some((id, &o.value)),
            _ => None,
        })
        .collect();
    assert_eq!(copies.len(), 3, "{copies:?}");
    let copy = |description: &str| {
        copies
            .iter()
            .find(|(_, value)| value["description"] == description)
            .copied()
            .unwrap_or_else(|| panic!("no {description}: {copies:?}"))
    };
    let (user, _) = copy("role 10 (first)");
    let (admin, admin_role) = copy("role 12 (first)");
    let (nested, nested_role) = copy("role 13 (first)");
    for (id, _) in &copies {
        assert!((1 << 30..1 << 31).contains(id), "{id}");
    }
    assert_eq!(admin_role["enabledPermissions"]["sysAccountGet"], true);
    assert!(
        admin_role["enabledPermissions"]
            .get("impersonate")
            .is_none()
    );
    let sorted = |mut ids: Vec<u64>| {
        ids.sort_unstable();
        ids
    };
    assert_eq!(sorted(parents(nested_role)), sorted(vec![user, admin]));
    assert_eq!(parents(converted(&outcome, "x:Role", 14)), [nested]);
    let roles = |id| sorted(parents(&converted(&outcome, "x:Account", id)["roles"]));
    assert_eq!(roles(21), sorted(vec![user, admin]));
    assert_eq!(roles(22), [14]);
    assert_eq!(roles(23), sorted(vec![user, nested]));
    assert_eq!(roles(25), [12]);
    assert_eq!(
        converted(&outcome, "x:Role", 12)["enabledPermissions"]["impersonate"],
        true
    );
    let position = |id| {
        outcome
            .objects
            .iter()
            .position(|o| o.key == ObjectKey::with_id("x:Role", id))
    };
    assert!(position(user) < position(nested) && position(nested) < position(14));
    assert!(outcome.report.entries.iter().any(|e| {
        e.level() == Level::Warning
            && e.to_string()
                .contains("system-level permissions impersonate")
    }));

    let mut objects = tenant_objects();
    objects.retain(|o| o.key != ObjectKey::with_id("x:Account", 21));
    objects.reverse();
    for object in &mut objects {
        if object.key == ObjectKey::with_id("x:Role", 10) {
            object.value["enabledPermissions"]["pop3Authenticate"] = true.into();
        }
    }
    let changed = convert(objects);
    assert_eq!(
        converted(&changed, "x:Role", user)["enabledPermissions"]["pop3Authenticate"],
        true
    );
    assert_eq!(parents(converted(&changed, "x:Role", 14)), [nested]);

    let mut objects = tenant_objects();
    objects.retain(|o| {
        ![14, 21, 22, 23]
            .iter()
            .any(|id| o.key.instance == Instance::Id(*id))
    });
    let unused = convert(objects);
    assert!(
        !unused
            .objects
            .iter()
            .any(|o| &*o.key.object == "x:Role" && o.value.get("memberTenantId").is_some())
    );
}

// A role of another tenant is copied too, and the copy's parents move to the tenant that uses it.
#[test]
fn roles_of_another_tenant_are_copied() {
    let mapping = Mapping::embedded().expect("mapping");
    let answers = Answers::default();
    let mut objects = tenant_objects();
    objects.push(SourceObject {
        key: ObjectKey::with_id("x:Role", 15),
        value: json!({"description": "other", "memberTenantId": "c",
            "roleIds": {"k": true}, "enabledPermissions": {}}),
    });
    for object in &mut objects {
        if object.key == ObjectKey::with_id("x:Account", 26) {
            object.value["roles"] = json!({"@type": "Custom", "roleIds": {"p": true}});
        }
    }
    let outcome = mapping
        .session(Direction::Forward, &answers, options())
        .convert_all(objects);
    assert!(outcome.is_complete(), "{:?}", outcome.report.entries);
    let [copy] = parents(&converted(&outcome, "x:Account", 26)["roles"])[..] else {
        panic!("one role expected");
    };
    let copy = converted(&outcome, "x:Role", copy);
    assert_eq!(copy["description"], "other (first)");
    let [parent] = parents(copy)[..] else {
        panic!("one parent expected");
    };
    assert_eq!(
        converted(&outcome, "x:Role", parent)["description"],
        "role 10 (first)"
    );
}
