//! The catalog: the roles it names when one is unknown, and the positions a table gives.

use co_core::Build;
use co_roles::roles::{
    Catalog,
    CatalogError,
    Position,
};

use super::fixture::Outcome;

/// A positions table with a row that names no card.
const ORG: &str = "\
| position | card | reports to | works in flow steps | approves |
|---|---|---|---|---|
| **Ada** (founder) | — | — | 4 | what goes live |
| **Developer** | `developer`, and `reviewer` when reading a colleague's | team lead | 6 building | its own work as finished |
";

/// A key the catalog lacks is refused with the keys it has, in `roles.toml`'s order.
#[test]
fn an_unknown_role_names_the_roles_in_file_order() -> Outcome {
    let catalog = Catalog::load(&Build::compiled())?;
    let keys: Vec<&str> = catalog.roles.keys().map(String::as_str).collect();
    let refused = catalog.role("intern").err().map(|e| e.to_string());
    assert_eq!(
        refused,
        Some(format!("no role \"intern\"; roles: {}", keys.join(", ")))
    );
    assert!(matches!(
        catalog.role("intern"),
        Err(CatalogError::Invalid(_))
    ));
    Ok(())
}

#[test]
fn positions_skip_rows_without_a_card() {
    let positions = Position::table(ORG);
    assert_eq!(positions.keys().collect::<Vec<_>>(), ["Developer"]);
    assert_eq!(positions["Developer"].cards, ["developer", "reviewer"]);
}
