//! `At`: the moments co writes in its logs, read and written back the same.

use co_core::At;
use jiff::Timestamp;
use std::{
    error::Error,
    time::Duration,
};

#[test]
fn a_moment_writes_back_as_it_was_read() -> Result<(), Box<dyn Error>> {
    for text in [
        "2026-12-17T10:33:00+00:00",
        "2026-03-01T23:59:59+02:00",
        "2026-03-01T00:00:00-05:30",
        "2026-12-17T10:33:00.482113+00:00",
        "2026-12-17T10:33:00.000001+00:00",
    ] {
        assert_eq!(text.parse::<At>()?.to_string(), text);
    }
    Ok(())
}

#[test]
fn a_moment_is_a_json_string_in_the_same_form() -> Result<(), Box<dyn Error>> {
    let at: At = serde_json::from_str(r#""2026-12-17T10:33:00+00:00""#)?;
    assert_eq!(
        serde_json::to_string(&at)?,
        r#""2026-12-17T10:33:00+00:00""#
    );
    Ok(())
}

#[test]
fn a_new_moment_drops_what_is_finer_than_a_second() -> Result<(), Box<dyn Error>> {
    assert_eq!(
        At::from("2026-12-17T10:33:00.999Z".parse::<Timestamp>()?).to_string(),
        "2026-12-17T10:33:00+00:00"
    );
    assert_eq!(
        At::from("1969-12-31T23:59:59.5Z".parse::<Timestamp>()?).to_string(),
        "1969-12-31T23:59:59+00:00"
    );
    Ok(())
}

#[test]
fn an_exact_moment_keeps_microseconds_and_drops_what_is_finer()
-> Result<(), Box<dyn Error>> {
    for (moment, written) in [
        (
            "2026-12-17T10:33:00.482113789Z",
            "2026-12-17T10:33:00.482113+00:00",
        ),
        (
            "2026-12-17T12:33:00.000001999+02:00",
            "2026-12-17T10:33:00.000001+00:00",
        ),
        (
            "2026-12-17T10:33:00.000000999Z",
            "2026-12-17T10:33:00+00:00",
        ),
        (
            "1969-12-31T23:59:59.5000005Z",
            "1969-12-31T23:59:59.500000+00:00",
        ),
    ] {
        let at = At::exact(moment.parse::<Timestamp>()?);
        assert_eq!(at.to_string(), written, "{moment}");
        assert_eq!(
            written.parse::<At>()?.to_string(),
            written,
            "{moment} reads back the same"
        );
    }
    Ok(())
}

#[test]
fn a_text_in_another_form_is_refused() {
    for text in [
        "2026-12-17T10:33:00Z",
        "2026-12-17T10:33:00.5+00:00",
        "2026-12-17T10:33:00.482+00:00",
        "2026-12-17T10:33:00.000000+00:00",
        "2026-12-17T10:33:00.482113000+00:00",
        "2026-12-17 10:33:00+00:00",
        "2026-12-17T10:33:00+0000",
        "+2026-12-17T10:33:00+00:00",
        "2026-12-17",
        "",
    ] {
        assert!(text.parse::<At>().is_err(), "{text:?} read as a moment");
    }
}

#[test]
fn moments_compare_by_instant_across_offsets() -> Result<(), Box<dyn Error>> {
    assert!(
        "2026-12-17T10:33:00+02:00".parse::<At>()?
            < "2026-12-17T09:33:00+00:00".parse::<At>()?
    );
    assert_eq!(
        "2026-12-17T12:33:00+02:00".parse::<At>()?,
        "2026-12-17T10:33:00+00:00".parse::<At>()?
    );
    assert!(
        "2026-12-17T10:33:00+00:00".parse::<At>()?
            < "2026-12-17T10:33:00.000001+00:00".parse::<At>()?
    );
    Ok(())
}

#[test]
fn a_span_moves_a_moment_to_the_second_at_its_offset() -> Result<(), Box<dyn Error>> {
    let at: At = "2026-12-17T10:33:00+00:00".parse()?;
    assert_eq!(
        (at + Duration::from_secs(120)).to_string(),
        "2026-12-17T10:35:00+00:00"
    );
    assert_eq!(
        (at - Duration::from_secs(120)).to_string(),
        "2026-12-17T10:31:00+00:00"
    );
    assert_eq!(
        (at + Duration::from_millis(1_500)).to_string(),
        "2026-12-17T10:33:01+00:00"
    );
    assert_eq!(
        (at - Duration::from_millis(1_500)).to_string(),
        "2026-12-17T10:32:58+00:00"
    );
    let east: At = "2026-12-17T10:33:00+02:00".parse()?;
    assert_eq!(
        (east + Duration::from_secs(60)).to_string(),
        "2026-12-17T10:34:00+02:00"
    );
    Ok(())
}

#[test]
fn a_moment_with_microseconds_keeps_them_across_a_span() -> Result<(), Box<dyn Error>> {
    let at: At = "2026-12-17T10:33:00.482113+00:00".parse()?;
    assert_eq!(
        (at + Duration::from_secs(60)).to_string(),
        "2026-12-17T10:34:00.482113+00:00"
    );
    assert_eq!(
        (at - Duration::from_nanos(1_500)).to_string(),
        "2026-12-17T10:33:00.482111+00:00"
    );
    let before: At = "1969-12-31T23:59:59.000001+00:00".parse()?;
    assert_eq!(
        (before - Duration::from_nanos(500)).to_string(),
        "1969-12-31T23:59:59+00:00"
    );
    Ok(())
}

#[test]
fn a_span_past_the_calendar_stops_at_its_end() -> Result<(), Box<dyn Error>> {
    let at: At = "2026-12-17T10:33:00+00:00".parse()?;
    assert!(at + Duration::MAX > at);
    assert!(at - Duration::MAX < at);
    Ok(())
}

/// A moment gives back the instant it names, whatever offset it was written at.
#[test]
fn a_moment_gives_its_instant() -> Result<(), Box<dyn Error>> {
    let utc: At = "2026-12-17T12:00:00+00:00".parse()?;
    let east: At = "2026-12-17T14:00:00+02:00".parse()?;
    let expected: Timestamp = "2026-12-17T12:00:00Z".parse()?;
    assert_eq!(
        (Timestamp::from(utc), Timestamp::from(east)),
        (expected, expected)
    );
    Ok(())
}
