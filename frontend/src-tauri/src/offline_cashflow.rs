use std::{collections::BTreeMap, sync::OnceLock};

use serde::{Deserialize, Serialize};
use time::{Date, Month};

const MODEL_JSON: &str = include_str!("../resources/cashflow_model_v1.json");
const INVALID_INPUT: &str = "The cash-flow forecast dates or transactions are invalid.";
const MODEL_UNAVAILABLE: &str = "The offline seven-day cash-flow model is unavailable.";
const FEATURE_NAMES: [&str; 36] = [
    "expense_lag_1",
    "expense_lag_7",
    "expense_lag_14",
    "expense_lag_28",
    "rolling_mean_7",
    "rolling_mean_14",
    "rolling_mean_28",
    "rolling_std_7",
    "rolling_std_28",
    "recent_week_expense",
    "previous_week_expense",
    "week_over_week_change",
    "trend_7_vs_28",
    "user_avg_daily_expense_to_date",
    "cat_Food_sum_7",
    "cat_Food_sum_28",
    "cat_Transport_sum_7",
    "cat_Transport_sum_28",
    "cat_Shopping_sum_7",
    "cat_Shopping_sum_28",
    "cat_Education_sum_7",
    "cat_Education_sum_28",
    "cat_Healthcare_sum_7",
    "cat_Healthcare_sum_28",
    "cat_Bills_sum_7",
    "cat_Bills_sum_28",
    "cat_Entertainment_sum_7",
    "cat_Entertainment_sum_28",
    "cat_Other_sum_7",
    "cat_Other_sum_28",
    "income_sum_28",
    "days_since_income",
    "day_of_week",
    "day_of_month",
    "days_remaining_in_month",
    "window_has_month_start",
];
const CATEGORIES: [&str; 8] = [
    "Food",
    "Transport",
    "Shopping",
    "Education",
    "Healthcare",
    "Bills",
    "Entertainment",
    "Other",
];

static MODEL: OnceLock<Option<CashflowModel>> = OnceLock::new();

#[derive(Deserialize)]
struct CashflowModel {
    format_version: u32,
    model_name: String,
    estimator: String,
    horizon_days: u32,
    min_history_days: u32,
    limited_history_days: u32,
    training_data_type: String,
    feature_names: Vec<String>,
    scaler_mean: Vec<f64>,
    scaler_scale: Vec<f64>,
    linear_coefficients: Vec<f64>,
    linear_intercept: f64,
    residual_quantiles: ResidualQuantiles,
}

#[derive(Deserialize)]
struct ResidualQuantiles {
    q10: f64,
    q90: f64,
}

#[derive(Clone, Deserialize)]
pub struct CashflowTransaction {
    pub date: String,
    pub name: String,
    pub amount_paise: i64,
    pub category: Option<String>,
    pub transaction_type: String,
    pub note: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct CashflowForecastResult {
    pub user_id: String,
    pub status: String,
    pub message: String,
    pub forecast_date: Option<String>,
    pub prediction_period: Option<String>,
    pub predicted_expense_next_7_days: Option<f64>,
    pub typical_range: Option<[f64; 2]>,
    pub recent_week_expense: Option<f64>,
    pub difference_from_recent_week_pct: Option<f64>,
    pub history_days: u32,
    pub model_used: Option<String>,
    pub month_to_date_expense: Option<f64>,
    pub estimated_rest_of_month_expense: Option<f64>,
    pub observations: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Default)]
struct Daily {
    expense: f64,
    category: [f64; 8],
    income: f64,
}

pub fn predict(
    transactions: &[CashflowTransaction],
    forecast_date: &str,
) -> Result<CashflowForecastResult, &'static str> {
    let cutoff = parse_date(forecast_date)?;
    let mut result = CashflowForecastResult {
        user_id: "single_user".to_owned(),
        status: "no_data".to_owned(),
        message: String::new(),
        forecast_date: None,
        prediction_period: None,
        predicted_expense_next_7_days: None,
        typical_range: None,
        recent_week_expense: None,
        difference_from_recent_week_pct: None,
        history_days: 0,
        model_used: None,
        month_to_date_expense: None,
        estimated_rest_of_month_expense: None,
        observations: Vec::new(),
        warnings: Vec::new(),
    };

    let mut cleaned = Vec::<(Date, f64, String, String, String, Option<String>)>::new();
    for transaction in transactions {
        let date = parse_date(&transaction.date)?;
        if date > cutoff {
            continue;
        }
        if transaction.amount_paise <= 0 {
            continue;
        }
        let kind = normalize_type(&transaction.transaction_type);
        if kind.is_none() {
            continue;
        }
        let kind = kind.unwrap();
        let amount = transaction.amount_paise as f64 / 100.0;
        let category = if kind == "Income" {
            "Income".to_owned()
        } else if kind == "Transfer" {
            "Transfer".to_owned()
        } else {
            normalize_category(transaction.category.as_deref())
        };
        cleaned.push((
            date,
            amount,
            kind.to_owned(),
            category,
            transaction.name.clone(),
            transaction.note.clone(),
        ));
    }
    if cleaned.is_empty() {
        result.message = "No transactions found on or before the forecast date.".to_owned();
        return Ok(result);
    }

    cleaned.sort_by_key(|row| row.0);
    let start = cleaned.first().map(|row| row.0).unwrap();
    let mut daily = BTreeMap::<Date, Daily>::new();
    let mut date = start;
    loop {
        daily.insert(date, Daily::default());
        if date == cutoff {
            break;
        }
        date = date.next_day().ok_or(INVALID_INPUT)?;
    }

    for (date, amount, kind, category, name, note) in cleaned {
        let Some(day) = daily.get_mut(&date) else {
            continue;
        };
        if kind == "Income" {
            day.income += amount;
            continue;
        }
        if kind == "Transfer" {
            continue;
        }
        if is_credit_card_repayment(&category, &name, &note) {
            continue;
        }
        day.expense += amount;
        if let Some(index) = CATEGORIES
            .iter()
            .position(|name| *name == category.as_str())
        {
            day.category[index] += amount;
        } else {
            day.category[7] += amount;
        }
    }

    let n_days = u32::try_from(daily.len()).map_err(|_| INVALID_INPUT)?;
    result.history_days = n_days;
    result.forecast_date = Some(format_date(cutoff));
    let start_period = cutoff.next_day().ok_or(INVALID_INPUT)?;
    let end_period = advance_days(cutoff, 7).ok_or(INVALID_INPUT)?;
    result.prediction_period = Some(format!(
        "{} – {}",
        format_period(start_period),
        format_period(end_period)
    ));

    let spent_dates = daily
        .iter()
        .filter(|(_, day)| day.expense > 0.0)
        .map(|(date, _)| *date)
        .collect::<Vec<_>>();
    let days_quiet = if let Some(last) = spent_dates.last() {
        (cutoff - *last).whole_days()
    } else {
        n_days as i64
    };
    let model = model()?;
    if model.training_data_type == "synthetic" {
        result.warnings.push(
            "The model was trained on SYNTHETIC data: treat this as a demonstration, not as advice."
                .to_owned(),
        );
    }
    if days_quiet > 14 {
        result.warnings.push(format!(
            "No expenses were recorded for {days_quiet} days. If you stopped logging, this forecast may be too low."
        ));
    }

    if n_days < 7 {
        result.status = "insufficient_data".to_owned();
        result.message = format!(
            "Only {n_days} day(s) of history. At least {} days are needed for a reliable personalised forecast, so no number is shown yet.",
            model.min_history_days
        );
        return Ok(result);
    }
    if n_days < model.min_history_days {
        let average = daily.values().map(|day| day.expense).sum::<f64>() / n_days as f64;
        let prediction = python_round(average * 7.0);
        result.status = "baseline_only".to_owned();
        result.predicted_expense_next_7_days = Some(prediction);
        result.model_used = Some("simple average (low confidence)".to_owned());
        result.message = format!(
            "Only {n_days} days of history (reliable forecasts need {}+). This is just your average daily spending × 7, not a machine-learning forecast.",
            model.min_history_days
        );
        set_month_fields(&mut result, &daily, cutoff, prediction, model.horizon_days);
        return Ok(result);
    }

    let features = build_features(&daily, cutoff)?;
    if features.iter().any(|value| !value.is_finite()) {
        result.status = "insufficient_data".to_owned();
        result.message =
            "Some required features could not be computed from the available history.".to_owned();
        return Ok(result);
    }
    let prediction = predict_model(model, &features)?.max(0.0);
    let rounded = python_round(prediction);
    let recent = features[9];
    let q10 = model.residual_quantiles.q10;
    let q90 = model.residual_quantiles.q90;
    result.status = "ok".to_owned();
    result.model_used = Some(model.model_name.clone());
    result.predicted_expense_next_7_days = Some(rounded);
    result.typical_range = Some([
        python_round((prediction + q10).max(0.0)),
        python_round(prediction + q90),
    ]);
    result.recent_week_expense = Some(python_round(recent));
    if recent > 0.0 {
        result.difference_from_recent_week_pct =
            Some(python_round((prediction - recent) / recent * 100.0 * 10.0) / 10.0);
    }
    if n_days < model.limited_history_days {
        result.warnings.push(format!(
            "Limited history ({n_days} days): the forecast is less reliable than for users with 3+ months of data."
        ));
    }
    set_month_fields(&mut result, &daily, cutoff, prediction, model.horizon_days);
    result.observations = make_observations(&daily, cutoff);
    result.message = "Forecast based only on your own recent spending history.".to_owned();
    Ok(result)
}

fn build_features(daily: &BTreeMap<Date, Daily>, cutoff: Date) -> Result<[f64; 36], &'static str> {
    let dates = daily.keys().copied().collect::<Vec<_>>();
    let expenses = dates
        .iter()
        .map(|date| daily[date].expense)
        .collect::<Vec<_>>();
    let index = dates.len() - 1;

    let lag = |k: usize| {
        let offset = k - 1;
        if offset <= index {
            expenses[index - offset]
        } else {
            0.0
        }
    };
    let lag_1 = lag(1);
    let lag_7 = lag(7);
    let lag_14 = lag(14);
    let lag_28 = lag(28);

    let recent = rolling_sum(&expenses, index, 7);
    let previous = if index >= 7 {
        rolling_sum(&expenses, index - 7, 7)
    } else {
        0.0
    };
    let mean7 = rolling_mean(&expenses, index, 7);
    let mean14 = rolling_mean(&expenses, index, 14);
    let mean28 = rolling_mean(&expenses, index, 28);
    let std7 = rolling_std(&expenses, index, 7);
    let std28 = rolling_std(&expenses, index, 28);
    let trend = mean7 - mean28;
    let avg_to_date = expenses.iter().take(index + 1).sum::<f64>() / (index + 1) as f64;

    let mut values = Vec::<f64>::with_capacity(36);
    values.extend([
        lag_1,
        lag_7,
        lag_14,
        lag_28,
        mean7,
        mean14,
        mean28,
        std7,
        std28,
        recent,
        previous,
        recent - previous,
        trend,
        avg_to_date,
    ]);
    for category_index in 0..8 {
        values.push(rolling_category_sum(daily, cutoff, 7, category_index));
        values.push(rolling_category_sum(daily, cutoff, 28, category_index));
    }

    let income_values = dates
        .iter()
        .map(|date| daily[date].income)
        .collect::<Vec<_>>();
    values.push(rolling_sum(&income_values, index, 28));
    let last_income_index = income_values
        .iter()
        .enumerate()
        .rev()
        .find(|(_, income)| **income > 0.0)
        .map(|(i, _)| i);
    let days_since_income = match last_income_index {
        Some(i) => (index - i).min(60) as f64,
        None => 60.0,
    };
    values.push(days_since_income);

    let first_forecast = cutoff.next_day().ok_or(INVALID_INPUT)?;
    let weekday = f64::from(first_forecast.weekday().number_from_monday() - 1);
    values.push(weekday);
    values.push(f64::from(first_forecast.day()));
    let days_in_month = days_in_month(first_forecast.year(), first_forecast.month());
    values.push(f64::from(days_in_month - first_forecast.day()));
    let mut has_month_start = 0.0;
    for offset in 1..=7 {
        let date = advance_days(cutoff, offset).ok_or(INVALID_INPUT)?;
        if date.day() == 1 {
            has_month_start = 1.0;
        }
    }
    values.push(has_month_start);

    let array: [f64; 36] = values.try_into().map_err(|_| INVALID_INPUT)?;
    Ok(array)
}

fn rolling_sum(values: &[f64], index: usize, window: usize) -> f64 {
    let start = index.saturating_sub(window - 1);
    values[start..=index].iter().copied().sum()
}

fn rolling_mean(values: &[f64], index: usize, window: usize) -> f64 {
    if index + 1 < window {
        f64::NAN
    } else {
        rolling_sum(values, index, window) / window as f64
    }
}

fn rolling_std(values: &[f64], index: usize, window: usize) -> f64 {
    if index + 1 < window {
        return f64::NAN;
    }
    let start = index + 1 - window;
    let mean = rolling_mean(values, index, window);
    let sum = values[start..=index]
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>();
    (sum / (window - 1) as f64).sqrt()
}

fn rolling_category_sum(
    daily: &BTreeMap<Date, Daily>,
    cutoff: Date,
    window: u32,
    category_index: usize,
) -> f64 {
    let mut total = 0.0;
    for offset in 0..window {
        let mut date = cutoff;
        let mut valid = true;
        for _ in 0..offset {
            if let Some(previous) = date.previous_day() {
                date = previous;
            } else {
                valid = false;
                break;
            }
        }
        if valid {
            if let Some(day) = daily.get(&date) {
                total += day.category[category_index];
            }
        }
    }
    total
}

fn predict_model(model: &CashflowModel, features: &[f64; 36]) -> Result<f64, &'static str> {
    if model.format_version != 1
        || model.estimator != "Pipeline(StandardScaler,LinearRegression)"
        || model.feature_names.len() != 36
        || model.scaler_mean.len() != 36
        || model.scaler_scale.len() != 36
        || model.linear_coefficients.len() != 36
        || model.horizon_days != 7
    {
        return Err(MODEL_UNAVAILABLE);
    }
    if model
        .feature_names
        .iter()
        .zip(FEATURE_NAMES)
        .any(|(actual, expected)| actual != expected)
    {
        return Err(MODEL_UNAVAILABLE);
    }
    let mut prediction = model.linear_intercept;
    for index in 0..36 {
        let scale = model.scaler_scale[index];
        if !scale.is_finite() || scale == 0.0 {
            return Err(MODEL_UNAVAILABLE);
        }
        let scaled = (features[index] - model.scaler_mean[index]) / scale;
        prediction += model.linear_coefficients[index] * scaled;
    }
    if !prediction.is_finite() {
        return Err(MODEL_UNAVAILABLE);
    }
    Ok(prediction)
}

fn set_month_fields(
    result: &mut CashflowForecastResult,
    daily: &BTreeMap<Date, Daily>,
    cutoff: Date,
    prediction: f64,
    horizon: u32,
) {
    let month_start = Date::from_calendar_date(cutoff.year(), cutoff.month(), 1).ok();
    let month_to_date = month_start
        .and_then(|start| {
            daily
                .iter()
                .filter(|(date, _)| **date >= start && **date <= cutoff)
                .map(|(_, day)| day.expense)
                .reduce(|a, b| a + b)
        })
        .unwrap_or(0.0);
    result.month_to_date_expense = Some(python_round(month_to_date));
    let days_left = days_in_month(cutoff.year(), cutoff.month()) - cutoff.day();
    let rest = if days_left > 0 {
        prediction / horizon as f64 * f64::from(days_left)
    } else {
        0.0
    };
    result.estimated_rest_of_month_expense = Some(python_round(rest));
}

fn make_observations(daily: &BTreeMap<Date, Daily>, cutoff: Date) -> Vec<String> {
    let Ok(features) = build_features(daily, cutoff) else {
        return Vec::new();
    };
    let recent = features[9];
    let previous = features[10];
    let mut observations = Vec::new();
    if previous > 0.0
        && (recent - previous).abs() >= 200.0
        && ((recent - previous).abs() / previous) >= 0.15
    {
        let pct = (recent - previous) / previous * 100.0;
        observations.push(format!(
            "Your latest week's expenses (₹{:.0}) were {:.0}% {} than the week before (₹{:.0}).",
            recent,
            pct.abs(),
            if pct > 0.0 { "higher" } else { "lower" },
            previous
        ));
    }
    let m14 = features[5];
    let m28 = features[6];
    if m28 > 0.0 && (m14 - m28).abs() / m28 >= 0.10 && (m14 - m28).abs() * 7.0 >= 200.0 {
        observations.push(format!(
            "Your recent 14-day average spending (₹{:.0}/day) is {} your 28-day average (₹{:.0}/day).",
            m14,
            if m14 > m28 { "above" } else { "below" },
            m28
        ));
    }
    observations
}

fn normalize_type(value: &str) -> Option<&'static str> {
    match value.trim().to_ascii_lowercase().as_str() {
        "expense" | "expenses" | "debit" | "dr" | "spent" => Some("Expense"),
        "income" | "credit" | "cr" | "deposit" | "salary" | "allowance" => Some("Income"),
        "transfer" | "transfers" => Some("Transfer"),
        _ => None,
    }
}

fn normalize_category(value: Option<&str>) -> String {
    match value.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "food" | "food & dining" | "dining" | "groceries" | "restaurant" | "snacks" => {
            "Food".to_owned()
        }
        "transport" | "transportation" | "travel" | "commute" | "fuel" => "Transport".to_owned(),
        "shopping" | "clothing" => "Shopping".to_owned(),
        "education" | "books" | "stationery" | "tuition" => "Education".to_owned(),
        "healthcare" | "health" | "medical" | "pharmacy" => "Healthcare".to_owned(),
        "bills" | "utilities" | "recharge" | "subscription" | "subscriptions" => "Bills".to_owned(),
        "entertainment" | "movies" | "games" => "Entertainment".to_owned(),
        "transfer" | "income" => "Transfer".to_owned(),
        "" | "other" | "others" | "misc" | "miscellaneous" => "Other".to_owned(),
        _ => "Other".to_owned(),
    }
}

fn is_credit_card_repayment(category: &str, name: &str, note: &Option<String>) -> bool {
    if category != "Bills" {
        return false;
    }
    let text = format!(
        "{} {}",
        name.to_ascii_lowercase(),
        note.as_deref().unwrap_or("").to_ascii_lowercase()
    );
    text.contains("credit card bill")
        || text.contains("cc bill")
        || text.contains("credit card payment")
        || text.contains("credit card repayment")
        || text.contains("card repayment")
}

fn model() -> Result<&'static CashflowModel, &'static str> {
    MODEL
        .get_or_init(|| serde_json::from_str(MODEL_JSON).ok())
        .as_ref()
        .ok_or(MODEL_UNAVAILABLE)
}

fn parse_date(value: &str) -> Result<Date, &'static str> {
    if value.len() != 10 {
        return Err(INVALID_INPUT);
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return Err(INVALID_INPUT);
    }
    let year = value[0..4].parse().map_err(|_| INVALID_INPUT)?;
    let month = Month::try_from(value[5..7].parse::<u8>().map_err(|_| INVALID_INPUT)?)
        .map_err(|_| INVALID_INPUT)?;
    let day = value[8..10].parse().map_err(|_| INVALID_INPUT)?;
    Date::from_calendar_date(year, month, day).map_err(|_| INVALID_INPUT)
}

fn format_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn format_period(date: Date) -> String {
    let month = match date.month() {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sep",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    };
    format!("{:02} {month}", date.day())
}

fn days_in_month(year: i32, month: Month) -> u8 {
    match month {
        Month::January
        | Month::March
        | Month::May
        | Month::July
        | Month::August
        | Month::October
        | Month::December => 31,
        Month::April | Month::June | Month::September | Month::November => 30,
        Month::February => {
            if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                29
            } else {
                28
            }
        }
    }
}

fn advance_days(date: Date, days: u32) -> Option<Date> {
    let mut date = date;
    for _ in 0..days {
        date = date.next_day()?;
    }
    Some(date)
}

fn python_round(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    let floor = value.floor();
    let fraction = value - floor;
    if fraction > 0.5 {
        floor + 1.0
    } else if fraction < 0.5 {
        floor
    } else if (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    const FIXTURES_JSON: &str = include_str!("../resources/cashflow_reference_v1.json");

    #[derive(Deserialize)]
    struct Fixtures {
        numerical_tolerance_rupees: f64,
        cases: Vec<FixtureCase>,
    }

    #[derive(Deserialize)]
    struct FixtureCase {
        name: String,
        forecast_date: Option<String>,
        transactions: Vec<FixtureTransaction>,
        expected: FixtureExpected,
    }

    #[derive(Deserialize)]
    struct FixtureTransaction {
        date: String,
        name: String,
        amount: f64,
        category: String,
        #[serde(rename = "type")]
        transaction_type: String,
        note: Option<String>,
    }

    #[derive(Deserialize)]
    struct FixtureExpected {
        status: String,
        #[serde(default)]
        predicted_expense_next_7_days: Option<f64>,
        history_days: u32,
        forecast_date: Option<String>,
    }

    #[test]
    fn exported_model_contract_is_valid() {
        let model_document: serde_json::Value =
            serde_json::from_str(MODEL_JSON).expect("Model 3 JSON should parse");
        assert_eq!(model_document["format_version"], 1);
        assert_eq!(model_document["horizon_days"], 7);
        assert_eq!(
            model_document["feature_names"].as_array().unwrap().len(),
            36
        );
        model().expect("exported Model 3 should validate");
    }

    #[test]
    fn predictions_match_python_reference_fixtures() {
        let fixtures: Fixtures =
            serde_json::from_str(FIXTURES_JSON).expect("reference fixtures should parse");
        for case in fixtures.cases {
            let transactions = case
                .transactions
                .iter()
                .map(|row| CashflowTransaction {
                    date: row.date.clone(),
                    name: row.name.clone(),
                    amount_paise: python_round(row.amount * 100.0).max(0.0) as i64,
                    category: Some(row.category.clone()),
                    transaction_type: row.transaction_type.clone(),
                    note: row.note.clone(),
                })
                .collect::<Vec<_>>();
            let cutoff = case.forecast_date.as_deref().unwrap_or("2026-01-01");
            let actual = predict(&transactions, cutoff).expect("prediction should succeed");

            assert_eq!(actual.status, case.expected.status, "{}", case.name);
            assert_eq!(
                actual.history_days, case.expected.history_days,
                "{}",
                case.name
            );
            match (
                actual.predicted_expense_next_7_days,
                case.expected.predicted_expense_next_7_days,
            ) {
                (Some(actual), Some(expected)) => assert!(
                    (actual - expected).abs() <= fixtures.numerical_tolerance_rupees,
                    "{}: Rust={actual}, Python={expected}",
                    case.name
                ),
                (None, None) => {}
                (actual, expected) => panic!(
                    "{}: prediction presence differs, Rust={actual:?}, Python={expected:?}",
                    case.name
                ),
            }
        }
    }
}
