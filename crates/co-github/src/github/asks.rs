//! What a read asks GitHub's API, the same whether `gh` or a connection carries it.

use std::fmt;

/// One read.
pub(crate) enum Asks<'a> {
    /// The REST answer at a route.
    Route(&'a str),
    /// Every page of the list at a route.
    Pages(&'a str),
    /// A GraphQL query with its variables, all of them texts.
    Query {
        query: &'a str,
        texts: &'a [(&'a str, &'a str)],
    },
}

impl Asks<'_> {
    /// The arguments that have `gh` ask it.
    pub(crate) fn args(&self) -> Vec<String> {
        match self {
            Asks::Route(route) => vec!["api".to_owned(), (*route).to_owned()],
            Asks::Pages(route) => vec![
                "api".to_owned(),
                "--paginate".to_owned(),
                (*route).to_owned(),
            ],
            Asks::Query { query, texts } => {
                // gh keeps the last value of a repeated field, so the query goes last: no variable can stand in for it.
                let fields = texts.iter().copied().chain([("query", *query)]);
                let fields = fields
                    .flat_map(|(name, text)| ["-f".to_owned(), format!("{name}={text}")]);
                ["api", "graphql"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain(fields)
                    .collect()
            }
        }
    }

    /// The route it goes to, a list's with as many items to a page as GitHub gives.
    pub(crate) fn route(&self) -> String {
        match self {
            Asks::Route(route) => (*route).to_owned(),
            Asks::Pages(route) if route.contains("per_page=") => (*route).to_owned(),
            Asks::Pages(route) => format!(
                "{route}{}per_page=100",
                if route.contains('?') { '&' } else { '?' }
            ),
            Asks::Query { .. } => "graphql".to_owned(),
        }
    }
}

/// For an error: a query without its text.
impl fmt::Display for Asks<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Asks::Route(route) | Asks::Pages(route) => f.write_str(route),
            Asks::Query { .. } => f.write_str("graphql"),
        }
    }
}
