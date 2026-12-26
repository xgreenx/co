//! A member's harness name, as its hire and `build/harness.toml` spell it.

use co_adapters::{
    UnknownVendor,
    Vendor,
};

/// Each vendor reads back from the name it prints.
#[test]
fn a_vendor_reads_back_from_its_name() {
    for vendor in Vendor::ALL {
        assert_eq!(vendor.to_string().parse::<Vendor>(), Ok(vendor));
    }
    assert_eq!("kimi".parse::<Vendor>(), Ok(Vendor::Kimi));
}

/// A name no adapter runs is refused by that name, a near one and another case included.
#[test]
fn a_name_no_adapter_runs_is_refused() {
    for name in ["claude", "Kimi", "kimi ", ""] {
        assert_eq!(name.parse::<Vendor>(), Err(UnknownVendor(name.to_owned())));
    }
}
