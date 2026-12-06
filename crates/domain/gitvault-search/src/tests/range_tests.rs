//! Range qualifiers (range_filter.rb, date_range_filter.rb).

use crate::filter::{DateRound, Filter, RangeBounds, RangeValue};
use crate::range::{match_range_expression, range_filter_for, RangeExpr, RangeKind};

fn num(field: &str, v: &str) -> Result<Option<Filter>, String> {
    range_filter_for(field, v, RangeKind::Numeric)
}

fn date(v: &str) -> Result<Option<Filter>, String> {
    range_filter_for("created_at", v, RangeKind::Date)
}

fn n(x: f64) -> Option<RangeValue> {
    Some(RangeValue::Number(x))
}

fn d(v: &str, round: Option<DateRound>) -> Option<RangeValue> {
    Some(RangeValue::Date { value: v.to_string(), round })
}

fn range(field: &str, b: RangeBounds) -> Option<Filter> {
    Some(Filter::Range { field: field.into(), bounds: b })
}

#[test]
fn expression_matching() {
    assert_eq!(match_range_expression(">=10"), Some(RangeExpr::Cmp(">=".into(), "10".into())));
    assert_eq!(match_range_expression("> 10"), Some(RangeExpr::Cmp(">".into(), "10".into())));
    assert_eq!(match_range_expression("10..20"), Some(RangeExpr::FromTo("10".into(), "20".into())));
    // Greedy `\S+` keeps a dot: legacy reads `10...20` as `10.` .. `20`.
    assert_eq!(match_range_expression("10...20"), Some(RangeExpr::FromTo("10.".into(), "20".into())));
    assert_eq!(match_range_expression("1.5..2.5"), Some(RangeExpr::FromTo("1.5".into(), "2.5".into())));
    assert_eq!(match_range_expression("*..5"), Some(RangeExpr::FromTo("*".into(), "5".into())));
    assert_eq!(match_range_expression("10"), None);
    // `=?` gives back the `=` when nothing follows it.
    assert_eq!(match_range_expression(">="), Some(RangeExpr::Cmp(">".into(), "=".into())));
    // The expression is searched anywhere in the value.
    assert_eq!(match_range_expression("abc<5"), Some(RangeExpr::Cmp("<".into(), "5".into())));
}

#[test]
fn numeric_comparators() {
    assert_eq!(num("followers", ">10"), Ok(range("followers", RangeBounds { gt: n(10.0), ..Default::default() })));
    assert_eq!(num("followers", ">=10"), Ok(range("followers", RangeBounds { gte: n(10.0), ..Default::default() })));
    assert_eq!(num("followers", "<10"), Ok(range("followers", RangeBounds { lt: n(10.0), ..Default::default() })));
    assert_eq!(num("followers", "<=10"), Ok(range("followers", RangeBounds { lte: n(10.0), ..Default::default() })));
}

#[test]
fn numeric_ranges_and_wildcards() {
    assert_eq!(num("size", "10..20"), Ok(range("size", RangeBounds { gte: n(10.0), lte: n(20.0), ..Default::default() })));
    assert_eq!(num("size", "10..*"), Ok(range("size", RangeBounds { gte: n(10.0), ..Default::default() })));
    assert_eq!(num("size", "*..20"), Ok(range("size", RangeBounds { lte: n(20.0), ..Default::default() })));
    assert_eq!(num("size", "*..*"), Ok(None));
}

#[test]
fn numeric_single_value_is_term() {
    assert_eq!(num("forks", "5"), Ok(Some(Filter::term("forks", serde_json::json!(5.0)))));
    assert_eq!(num("forks", "1_000"), Ok(Some(Filter::term("forks", serde_json::json!(1000.0)))));
    assert_eq!(num("forks", "0x10"), Ok(Some(Filter::term("forks", serde_json::json!(16.0)))));
}

#[test]
fn numeric_errors_match_legacy() {
    assert_eq!(num("forks", "abc"), Err("\"abc\" is not a numeric value - please provide an integer value".into()));
    assert_eq!(num("forks", ">abc"), Err("\"abc\" is not a numeric value - please provide an integer value".into()));
    assert_eq!(num("forks", "1..x"), Err("\"x\" is not a numeric value - please provide an integer value".into()));
    assert_eq!(
        num("forks", "20..10"),
        Err("the lower bound of the range (20 .. 10) is greater than the upper bound".into())
    );
    assert_eq!(num("forks", "10...20"), Err("\"10.\" is not a numeric value - please provide an integer value".into()));
    assert_eq!(num("forks", ">="), Err("\"=\" is not a numeric value - please provide an integer value".into()));
}

#[test]
fn date_partial_values_round() {
    assert_eq!(
        date("2016"),
        Ok(range("created_at", RangeBounds { gte: d("2016", Some(DateRound::Year)), lte: d("2016", Some(DateRound::Year)), ..Default::default() }))
    );
    assert_eq!(
        date("2016-09"),
        Ok(range("created_at", RangeBounds { gte: d("2016-09", Some(DateRound::Month)), lte: d("2016-09", Some(DateRound::Month)), ..Default::default() }))
    );
    assert_eq!(
        date(">2016-09-24"),
        Ok(range("created_at", RangeBounds { gt: d("2016-09-24", Some(DateRound::Day)), ..Default::default() }))
    );
    assert_eq!(
        date("<=2016-09-24T14"),
        Ok(range("created_at", RangeBounds { lte: d("2016-09-24T14", Some(DateRound::Hour)), ..Default::default() }))
    );
}

#[test]
fn date_es_value_has_rounding_suffix() {
    assert_eq!(d("2016-09", Some(DateRound::Month)).unwrap().es_value(), serde_json::json!("2016-09||/M"));
    assert_eq!(d("2016-09-24T14:30", None).unwrap().es_value(), serde_json::json!("2016-09-24T14:30"));
}

#[test]
fn date_minute_value_is_a_term() {
    assert_eq!(date("2016-09-24T14:30"), Ok(Some(Filter::term("created_at", "2016-09-24T14:30"))));
    assert_eq!(date("2016-09-24T14:30:05"), Ok(Some(Filter::term("created_at", "2016-09-24T14:30:05"))));
    assert_eq!(date("2016-09-24T14:30:05Z"), Ok(Some(Filter::term("created_at", "2016-09-24T14:30:05Z"))));
}

#[test]
fn date_backwards_range_is_swapped() {
    assert_eq!(
        date("2017-01-01..2016-01-01"),
        Ok(range("created_at", RangeBounds {
            gte: d("2016-01-01", Some(DateRound::Day)),
            lte: d("2017-01-01", Some(DateRound::Day)),
            ..Default::default()
        }))
    );
}

#[test]
fn date_open_ranges() {
    assert_eq!(
        date("2016-01-01..*"),
        Ok(range("created_at", RangeBounds { gte: d("2016-01-01", Some(DateRound::Day)), ..Default::default() }))
    );
    assert_eq!(date("*..*"), Ok(None));
}

#[test]
fn date_errors_match_legacy() {
    let fmt = |v: &str| format!("\"{v}\" is not a recognized date/time format. Please provide an ISO 8601 date/time value, such as YYYY-MM-DD.");
    assert_eq!(date("yesterday"), Err(fmt("yesterday")));
    assert_eq!(date("2016-13"), Err(fmt("2016-13")));
    assert_eq!(date("2016-02-30"), Err(fmt("2016-02-30")));
    assert_eq!(date(">true"), Err(fmt("true")));
    assert_eq!(date("2016/01/01"), Err(fmt("2016/01/01")));
    assert_eq!(date("1969"), Err("The year 1969 in \"1969\" is outside the accepted range 1970 to 2970.".into()));
    assert_eq!(date(">=3000-01-01"), Err("The year 3000 in \"3000-01-01\" is outside the accepted range 1970 to 2970.".into()));
}

#[test]
fn leap_day_is_valid() {
    assert!(date("2016-02-29").is_ok());
    assert!(date("2015-02-29").is_err());
}
