//! The filter structure a backend evaluates. It mirrors the Elasticsearch
//! filter hashes the legacy filters build (`{term:}`, `{terms:}`, `{range:}`,
//! `{exists:}`, `{prefix:}`, `{bool:}`), so an Elasticsearch adapter is a
//! direct translation.

use serde_json::Value;

/// Date rounding for partial dates (legacy `DateRangeFilter#apply_rounding`,
/// packages/search/app/models/search/filters/date_range_filter.rb:52-61):
/// `||/y`, `||/M`, `||/d`, `||/h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateRound {
    Year,
    Month,
    Day,
    Hour,
}

impl DateRound {
    pub fn suffix(self) -> &'static str {
        match self {
            DateRound::Year => "||/y",
            DateRound::Month => "||/M",
            DateRound::Day => "||/d",
            DateRound::Hour => "||/h",
        }
    }
}

/// One bound of a range.
#[derive(Clone, Debug, PartialEq)]
pub enum RangeValue {
    Number(f64),
    /// A date as written (`2016`, `2016-09-24T14:00:00Z`) and its rounding.
    Date { value: String, round: Option<DateRound> },
}

impl RangeValue {
    /// The value as Elasticsearch takes it (`2016-09||/M`).
    pub fn es_value(&self) -> Value {
        match self {
            RangeValue::Number(n) => serde_json::json!(n),
            RangeValue::Date { value, round } => {
                Value::String(format!("{}{}", value, round.map_or("", DateRound::suffix)))
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeBounds {
    pub gt: Option<RangeValue>,
    pub gte: Option<RangeValue>,
    pub lt: Option<RangeValue>,
    pub lte: Option<RangeValue>,
}

impl RangeBounds {
    pub fn is_empty(&self) -> bool {
        self.gt.is_none() && self.gte.is_none() && self.lt.is_none() && self.lte.is_none()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    /// `{term: {field => value}}`; matches array fields by membership.
    Term { field: String, value: Value },
    /// `{terms: {field => values}}`: any of the values.
    Terms { field: String, values: Vec<Value> },
    Range { field: String, bounds: RangeBounds },
    Exists { field: String },
    /// `{prefix: {field => value}}`.
    Prefix { field: String, value: String },
    /// Case-insensitive text match on one field (legacy `QueryFilter`).
    Match { field: String, text: String },
    /// `{bool: …}`. A non-empty `should` needs at least one match
    /// (`minimum_should_match: 1`).
    Bool { must: Vec<Filter>, must_not: Vec<Filter>, should: Vec<Filter> },
    MatchAll,
    MatchNone,
}

impl Filter {
    pub fn term(field: &str, value: impl Into<Value>) -> Self {
        Filter::Term { field: field.to_string(), value: value.into() }
    }

    pub fn terms(field: &str, values: Vec<Value>) -> Self {
        Filter::Terms { field: field.to_string(), values }
    }

    pub fn exists(field: &str) -> Self {
        Filter::Exists { field: field.to_string() }
    }

    pub fn missing(field: &str) -> Self {
        Filter::negate(Filter::exists(field))
    }

    pub fn negate(f: Filter) -> Self {
        Filter::Bool { must: vec![], must_not: vec![f], should: vec![] }
    }

    pub fn all(must: Vec<Filter>) -> Self {
        Filter::Bool { must, must_not: vec![], should: vec![] }
    }

    pub fn any(should: Vec<Filter>) -> Self {
        Filter::Bool { must: vec![], must_not: vec![], should }
    }
}
