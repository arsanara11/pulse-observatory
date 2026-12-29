use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    pub filter: Option<FilterExpr>,
    pub pipeline: Option<Pipeline>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FilterExpr {
    Or(Vec<FilterExpr>),
    And(Vec<FilterExpr>),
    Not(Box<FilterExpr>),
    Predicate(Predicate),
    FreeText(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Predicate {
    pub field: String,
    pub op: CompareOp,
    pub value: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompareOp {
    Colon,
    Eq,
    Neq,
    Gt,
    Gte,
    Lt,
    Lte,
    Regex,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Str(String),
    Num(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pipeline {
    pub aggregations: Vec<AggCall>,
    pub group_by: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggCall {
    pub func: AggFunc,
    pub field: Option<String>,
}

impl AggCall {
    pub fn label(&self) -> String {
        match &self.field {
            Some(f) => format!("{}({})", self.func.as_str(), f),
            None => format!("{}()", self.func.as_str()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AggFunc {
    Count,
    ErrorRate,
    Avg,
    Min,
    Max,
    P50,
    P95,
    P99,
}

impl AggFunc {
    pub fn as_str(&self) -> &'static str {
        match self {
            AggFunc::Count => "count",
            AggFunc::ErrorRate => "error_rate",
            AggFunc::Avg => "avg",
            AggFunc::Min => "min",
            AggFunc::Max => "max",
            AggFunc::P50 => "p50",
            AggFunc::P95 => "p95",
            AggFunc::P99 => "p99",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "count" => Some(AggFunc::Count),
            "error_rate" => Some(AggFunc::ErrorRate),
            "avg" => Some(AggFunc::Avg),
            "min" => Some(AggFunc::Min),
            "max" => Some(AggFunc::Max),
            "p50" => Some(AggFunc::P50),
            "p95" => Some(AggFunc::P95),
            "p99" => Some(AggFunc::P99),
            _ => None,
        }
    }

    pub fn requires_field(&self) -> bool {
        !matches!(self, AggFunc::Count | AggFunc::ErrorRate)
    }
}
