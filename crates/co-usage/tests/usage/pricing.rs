//! Each request's tokens at its model's list price, and the tasks and PRs a text names.

use std::collections::BTreeSet;

use co_usage::{
    Tokens,
    refs::refs,
    tokens::{
        ClaudeUsage,
        PriceList,
    },
};

use crate::fixture::{
    CacheCreation,
    Company,
    Line,
    MODEL,
    PR_7,
    Usage,
    co,
};

impl Usage {
    /// It as Claude Code writes it, priced at `model`'s card.
    fn priced(&self, model: &str) -> Tokens {
        let text = serde_json::to_string(self).unwrap_or_else(|e| panic!("{e}"));
        serde_json::from_str::<ClaudeUsage>(&text)
            .unwrap_or_else(|e| panic!("{e}"))
            .tokens(model)
    }
}

fn near(found: f64, expected: f64) {
    assert!(
        (found - expected).abs() < 1e-9,
        "{found} against {expected}"
    );
}

#[test]
fn a_long_prompt_is_priced_at_the_models_second_card_whole() {
    let usage = |read: u64| Usage {
        input_tokens: 1_000,
        output_tokens: 1_000,
        cache_read_input_tokens: Some(read),
        ..Usage::default()
    };
    near(
        usage(99_000).priced("claude-haiku-5-5").usd,
        (1_000.0 * 0.10 + 99_000.0 * 0.01 + 1_000.0 * 0.50) / 1e6,
    );
    near(
        usage(99_001).priced("claude-haiku-5-5").usd,
        (1_000.0 * 0.50 + 99_001.0 * 0.05 + 1_000.0 * 2.50) / 1e6,
    );
    let million = Usage {
        input_tokens: 1_000_000,
        ..Usage::default()
    };
    near(million.priced("claude-sonnet-5").usd, 2.00);

    let printed = PriceList.to_string();
    let haiku = printed
        .lines()
        .filter(|line| line.starts_with("claude-haiku-5-5"))
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>();
    let page = "2026-12-22 https://platform.claude.com/docs/en/about-claude/pricing";
    assert_eq!(
        haiku,
        [
            format!("claude-haiku-5-5 0.100 0.125 0.200 0.010 0.500 {page}"),
            format!(
                "claude-haiku-5-5, prompt over 100000 0.500 0.625 1.000 0.050 2.500 {page}"
            ),
        ]
    );
}

#[test]
fn fable_5_2_and_astra_are_priced_at_their_list_cards() {
    let fable = Usage {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
        cache_read_input_tokens: Some(1_000_000),
        ..Usage::default()
    };
    // 8 input + 0.20 read + 40 output.
    near(fable.priced("claude-fable-5-2").usd, 48.20);
    // 8 input + 0.40 cached input + 40 output.
    near(
        Tokens::counted(1_000_000, 0, 1_000_000, 1_000_000)
            .priced("gpt-6.3-astra", 0)
            .usd,
        48.40,
    );
}

#[test]
fn opus_5_6_and_both_sonnets_are_priced_at_their_list_cards() {
    let usage = Usage {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
        cache_creation_input_tokens: Some(2_000_000),
        cache_read_input_tokens: Some(1_000_000),
        cache_creation: Some(CacheCreation {
            ephemeral_1h_input_tokens: 1_000_000,
            ephemeral_5m_input_tokens: 1_000_000,
        }),
    };
    // 4 input + 5 five-minute write + 8 one-hour write + 0.20 read + 20 output.
    near(usage.priced("claude-opus-5-6").usd, 37.2);
    // 2 input + 2.50 five-minute write + 4 one-hour write + 0.10 read + 10 output.
    near(usage.priced("claude-sonnet-5-6").usd, 18.6);
    near(usage.priced("claude-sonnet-5-5").usd, 18.6);
}

#[test]
fn cache_writes_are_priced_by_their_lifetime() {
    let usage = Usage {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
        cache_creation_input_tokens: Some(3_000_000),
        cache_read_input_tokens: Some(1_000_000),
        cache_creation: Some(CacheCreation {
            ephemeral_1h_input_tokens: 1_000_000,
            ephemeral_5m_input_tokens: 2_000_000,
        }),
    };
    // 4 input + 2 × 5 five-minute writes + 8 one-hour write + 0.20 read + 20 output.
    near(usage.priced(MODEL).usd, 42.2);
}

#[test]
fn a_model_without_a_card_costs_nothing_and_is_named() {
    let few = Tokens::counted(5, 0, 0, 0);
    let unknown = few.clone().priced("claude-unknown", 0);
    assert_eq!(
        (unknown.usd, unknown.unpriced),
        (0.0, BTreeSet::from(["claude-unknown".to_owned()]))
    );
    assert!(few.priced(MODEL, 0).unpriced.is_empty());
    // The records Claude Code writes itself name a model of their own and carry no tokens.
    assert_eq!(
        Tokens::default().priced("<synthetic>", 0),
        Tokens::default()
    );
}

#[test]
fn every_sum_of_a_turn_names_the_models_it_leaves_out_of_its_cost() {
    let company = Company::new();
    company.transcript("m").write(&[
        Line::user("Start on T-0002", "12:00"),
        Line::assistant("a1", 1_000_000, vec![], ""),
        Line::assistant("a2", 5, vec![], "").by("claude-unknown"),
        Line::user("Look at T-0001", "12:10"),
        Line::assistant("a3", 1_000_000, vec![], ""),
    ]);

    let document = company.answer(&co());

    let unknown = BTreeSet::from(["claude-unknown".to_owned()]);
    let spend = &document.tasks["T-0002"];
    assert_eq!(
        (&spend.total.unpriced, spend.total.usd, spend.total.input),
        (&unknown, 4.0, 1_000_005)
    );
    assert_eq!(spend.members["local_m"].tokens.unpriced, unknown);
    assert!(document.tasks["T-0001"].total.unpriced.is_empty());
}

#[test]
fn refs_find_task_ids_pr_links_and_pr_numbers() {
    assert_eq!(
        refs(&format!("T-0023 and {PR_7}, then PR 58 and PR #9")),
        vec!["#58", "#9", "T-0023", "o/r#7"]
    );
}
