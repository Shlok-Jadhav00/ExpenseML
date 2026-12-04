use std::{collections::BTreeMap, sync::OnceLock};

use serde::{Deserialize, Serialize};
use time::{Date, Month};

const MODEL_JSON: &str = include_str!("../resources/forecast_model_v1.json");
const MODEL_UNAVAILABLE: &str = "The offline spending forecast model is unavailable.";
const INVALID_FORECAST_INPUT: &str = "The forecast dates or spending history are invalid.";
const NEGATIVE_FORECAST: &str =
    "The experimental model returned an invalid negative spending forecast.";
const FEATURE_NAMES: [&str; 15] = [
    "lag_1",
    "lag_2",
    "lag_3",
    "lag_7",
    "lag_14",
    "lag_28",
    "rolling_3",
    "rolling_7",
    "rolling_14",
    "rolling_28",
    "day_of_week",
    "day_of_month",
    "month",
    "is_weekend",
    "day_number",
];
const EXPERIMENTAL_MESSAGE: &str = "Experimental forecast: this model was trained on synthetic spending data and has not been validated on real-world financial data.";
const MINIMUM_ELAPSED_DAYS: i64 = 28;
const TRAINING_DAY_NUMBER_MIN: usize = 28;
const TRAINING_DAY_NUMBER_MAX: usize = 363;
const ZERO_RECENT_HISTORY_WARNING: &str =
    "The most recent 28 daily totals are zero, so this estimate has no recent spending signal.";

static MODEL: OnceLock<Option<ForecastModel>> = OnceLock::new();

#[derive(Deserialize)]
struct ForecastModel {
    format_version: u32,
    estimator: String,
    loss: String,
    learning_rate: f64,
    base_prediction: f64,
    feature_names: Vec<String>,
    tree_input_dtype: String,
    training_day_number_min: usize,
    training_day_number_max: usize,
    n_estimators: usize,
    trees: Vec<RegressionTree>,
}

#[derive(Deserialize)]
struct RegressionTree {
    children_left: Vec<i32>,
    children_right: Vec<i32>,
    feature: Vec<i32>,
    threshold: Vec<f64>,
    value: Vec<f64>,
}

#[derive(Serialize, Deserialize)]
pub struct ForecastResult {
    pub status: String,
    pub predicted_amount: Option<f64>,
    pub prediction_date: String,
    pub feature_date: String,
    pub days_of_history: usize,
    pub message: Option<String>,
    pub warning: Option<String>,
}

struct FeatureSet {
    values: Option<[f64; FEATURE_NAMES.len()]>,
    prediction_date: Date,
    feature_date: Date,
    days_of_history: usize,
    message: Option<String>,
    zero_recent_history: bool,
}

pub fn feature_date_for_prediction(prediction_date: &str) -> Result<String, &'static str> {
    let prediction_date = parse_date(prediction_date)?;
    let feature_date = prediction_date
        .previous_day()
        .ok_or(INVALID_FORECAST_INPUT)?;
    Ok(format_date(feature_date))
}

pub fn predict(
    daily_totals: &[(String, f64)],
    prediction_date: &str,
    as_of_date: &str,
) -> Result<ForecastResult, &'static str> {
    let target_date = parse_date(prediction_date)?;
    let current_date = parse_date(as_of_date)?;
    if target_date < current_date {
        return Err(INVALID_FORECAST_INPUT);
    }

    let features = build_features(daily_totals, target_date)?;
    let prediction_date = format_date(features.prediction_date);
    let feature_date = format_date(features.feature_date);
    let Some(values) = features.values else {
        return Ok(ForecastResult {
            status: "Insufficient Data".to_owned(),
            predicted_amount: None,
            prediction_date,
            feature_date,
            days_of_history: features.days_of_history,
            message: features.message,
            warning: None,
        });
    };

    let model = model()?;
    let predicted_amount = evaluate_model(model, &values)?;
    if !predicted_amount.is_finite() {
        return Err(MODEL_UNAVAILABLE);
    }
    if predicted_amount < 0.0 {
        return Err(NEGATIVE_FORECAST);
    }

    let day_number = values[14] as usize;
    let mut messages = vec![EXPERIMENTAL_MESSAGE];
    if !(model.training_day_number_min..=model.training_day_number_max).contains(&day_number) {
        messages.push(
            "The day_number is outside the model's synthetic training range of 28 through 363; forecast reliability may be reduced.",
        );
    }

    Ok(ForecastResult {
        status: "OK".to_owned(),
        predicted_amount: Some(predicted_amount),
        prediction_date,
        feature_date,
        days_of_history: features.days_of_history,
        message: Some(messages.join(" ")),
        warning: features
            .zero_recent_history
            .then(|| ZERO_RECENT_HISTORY_WARNING.to_owned()),
    })
}

fn build_features(
    daily_totals: &[(String, f64)],
    prediction_date: Date,
) -> Result<FeatureSet, &'static str> {
    let feature_date = prediction_date
        .previous_day()
        .ok_or(INVALID_FORECAST_INPUT)?;
    let mut daily = BTreeMap::<Date, f64>::new();
    for (date, amount) in daily_totals {
        let date = parse_date(date)?;
        if !amount.is_finite() || *amount < 0.0 {
            return Err(INVALID_FORECAST_INPUT);
        }
        if date > feature_date {
            continue;
        }
        let total = daily.entry(date).or_default();
        *total += amount;
        if !total.is_finite() {
            return Err(INVALID_FORECAST_INPUT);
        }
    }

    let Some(first_date) = daily.first_key_value().map(|(date, _)| *date) else {
        return Ok(FeatureSet {
            values: None,
            prediction_date,
            feature_date,
            days_of_history: 0,
            message: Some("No expense history is available before the prediction date.".to_owned()),
            zero_recent_history: false,
        });
    };

    let elapsed_days = (feature_date - first_date).whole_days();
    let days_of_history = usize::try_from(elapsed_days + 1).map_err(|_| INVALID_FORECAST_INPUT)?;
    if elapsed_days < MINIMUM_ELAPSED_DAYS {
        return Ok(FeatureSet {
            values: None,
            prediction_date,
            feature_date,
            days_of_history,
            message: Some(
                "At least 29 inclusive calendar-date rows are required: the feature date must be at least 28 elapsed days after the first available date."
                    .to_owned(),
            ),
            zero_recent_history: false,
        });
    }

    let lag_1 = value_days_before(&daily, feature_date, 1)?;
    let lag_2 = value_days_before(&daily, feature_date, 2)?;
    let lag_3 = value_days_before(&daily, feature_date, 3)?;
    let lag_7 = value_days_before(&daily, feature_date, 7)?;
    let lag_14 = value_days_before(&daily, feature_date, 14)?;
    let lag_28 = value_days_before(&daily, feature_date, 28)?;
    let rolling_3 = rolling_average(&daily, feature_date, 3)?;
    let rolling_7 = rolling_average(&daily, feature_date, 7)?;
    let rolling_14 = rolling_average(&daily, feature_date, 14)?;
    let rolling_28 = rolling_average(&daily, feature_date, 28)?;
    let weekday = f64::from(feature_date.weekday().number_from_monday() - 1);
    let day_number = elapsed_days as usize;
    let values = [
        lag_1,
        lag_2,
        lag_3,
        lag_7,
        lag_14,
        lag_28,
        rolling_3,
        rolling_7,
        rolling_14,
        rolling_28,
        weekday,
        f64::from(feature_date.day()),
        f64::from(u8::from(feature_date.month())),
        if weekday >= 5.0 { 1.0 } else { 0.0 },
        day_number as f64,
    ];
    if values.iter().any(|value| !value.is_finite()) {
        return Err(INVALID_FORECAST_INPUT);
    }

    let zero_recent_history = (1..=28)
        .map(|days| value_days_before(&daily, feature_date, days))
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .all(|amount| *amount == 0.0);
    let mut messages = vec![EXPERIMENTAL_MESSAGE];
    if !(TRAINING_DAY_NUMBER_MIN..=TRAINING_DAY_NUMBER_MAX).contains(&day_number) {
        messages.push(
            "The day_number is outside the model's synthetic training range of 28 through 363; forecast reliability may be reduced.",
        );
    }

    Ok(FeatureSet {
        values: Some(values),
        prediction_date,
        feature_date,
        days_of_history,
        message: Some(messages.join(" ")),
        zero_recent_history,
    })
}

fn value_days_before(
    daily: &BTreeMap<Date, f64>,
    date: Date,
    days: u8,
) -> Result<f64, &'static str> {
    let mut target = date;
    for _ in 0..days {
        target = target.previous_day().ok_or(INVALID_FORECAST_INPUT)?;
    }
    Ok(daily.get(&target).copied().unwrap_or(0.0))
}

fn rolling_average(
    daily: &BTreeMap<Date, f64>,
    date: Date,
    window: u8,
) -> Result<f64, &'static str> {
    let mut total = 0.0;
    for days in 1..=window {
        total += value_days_before(daily, date, days)?;
    }
    Ok(total / f64::from(window))
}

fn evaluate_model(
    model: &ForecastModel,
    features: &[f64; FEATURE_NAMES.len()],
) -> Result<f64, &'static str> {
    let feature_values = features.map(|value| value as f32);
    if feature_values.iter().any(|value| !value.is_finite()) {
        return Err(INVALID_FORECAST_INPUT);
    }

    let mut prediction = model.base_prediction;
    for tree in &model.trees {
        let mut node_index = 0_usize;
        let mut reached_leaf = false;
        for _ in 0..tree.value.len() {
            let left = *tree
                .children_left
                .get(node_index)
                .ok_or(MODEL_UNAVAILABLE)?;
            let right = *tree
                .children_right
                .get(node_index)
                .ok_or(MODEL_UNAVAILABLE)?;
            if left == -1 && right == -1 {
                prediction += model.learning_rate * tree.value[node_index];
                reached_leaf = true;
                break;
            }
            if left < 0 || right < 0 {
                return Err(MODEL_UNAVAILABLE);
            }
            let feature_index =
                usize::try_from(tree.feature[node_index]).map_err(|_| MODEL_UNAVAILABLE)?;
            let feature_value = *feature_values.get(feature_index).ok_or(MODEL_UNAVAILABLE)?;
            let threshold = tree.threshold[node_index];
            node_index = usize::try_from(if f64::from(feature_value) <= threshold {
                left
            } else {
                right
            })
            .map_err(|_| MODEL_UNAVAILABLE)?;
        }
        if !reached_leaf {
            return Err(MODEL_UNAVAILABLE);
        }
    }
    Ok(prediction)
}

fn model() -> Result<&'static ForecastModel, &'static str> {
    MODEL
        .get_or_init(|| {
            let model = serde_json::from_str::<ForecastModel>(MODEL_JSON).ok()?;
            validate_model(&model).ok()?;
            Some(model)
        })
        .as_ref()
        .ok_or(MODEL_UNAVAILABLE)
}

fn validate_model(model: &ForecastModel) -> Result<(), &'static str> {
    let feature_names_match = model
        .feature_names
        .iter()
        .map(String::as_str)
        .eq(FEATURE_NAMES);
    if model.format_version != 1
        || model.estimator != "GradientBoostingRegressor"
        || model.loss != "huber"
        || model.tree_input_dtype != "float32"
        || !feature_names_match
        || model.n_estimators != model.trees.len()
        || model.n_estimators == 0
        || !model.learning_rate.is_finite()
        || model.learning_rate <= 0.0
        || !model.base_prediction.is_finite()
        || model.training_day_number_min > model.training_day_number_max
    {
        return Err(MODEL_UNAVAILABLE);
    }

    for tree in &model.trees {
        let node_count = tree.value.len();
        if node_count == 0
            || tree.children_left.len() != node_count
            || tree.children_right.len() != node_count
            || tree.feature.len() != node_count
            || tree.threshold.len() != node_count
        {
            return Err(MODEL_UNAVAILABLE);
        }
        for node in 0..node_count {
            let left = tree.children_left[node];
            let right = tree.children_right[node];
            if !tree.value[node].is_finite() || !tree.threshold[node].is_finite() {
                return Err(MODEL_UNAVAILABLE);
            }
            if left == -1 && right == -1 {
                if tree.feature[node] != -1 {
                    return Err(MODEL_UNAVAILABLE);
                }
            } else if left < 0
                || right < 0
                || usize::try_from(left).map_or(true, |index| index >= node_count)
                || usize::try_from(right).map_or(true, |index| index >= node_count)
                || usize::try_from(tree.feature[node])
                    .map_or(true, |index| index >= FEATURE_NAMES.len())
            {
                return Err(MODEL_UNAVAILABLE);
            }
        }
    }
    Ok(())
}

fn parse_date(value: &str) -> Result<Date, &'static str> {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| index == 4 || index == 7 || byte.is_ascii_digit())
    {
        return Err(INVALID_FORECAST_INPUT);
    }
    let year = value[0..4]
        .parse::<i32>()
        .map_err(|_| INVALID_FORECAST_INPUT)?;
    let month_number = value[5..7]
        .parse::<u8>()
        .map_err(|_| INVALID_FORECAST_INPUT)?;
    let day = value[8..10]
        .parse::<u8>()
        .map_err(|_| INVALID_FORECAST_INPUT)?;
    let month = Month::try_from(month_number).map_err(|_| INVALID_FORECAST_INPUT)?;
    Date::from_calendar_date(year, month, day).map_err(|_| INVALID_FORECAST_INPUT)
}

fn format_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{FEATURE_NAMES, MODEL_JSON, predict};
    use serde::Deserialize;

    const FIXTURES_JSON: &str = include_str!("../resources/forecast_reference_v1.json");

    #[derive(Deserialize)]
    struct ReferenceFixtures {
        format_version: u32,
        feature_names: Vec<String>,
        numerical_tolerance_rupees: f64,
        cases: Vec<ReferenceCase>,
    }

    #[derive(Deserialize)]
    struct ReferenceCase {
        name: String,
        prediction_date: String,
        daily_totals: Vec<DailyTotal>,
        features: Option<HashMap<String, f64>>,
        expected: ReferenceOutput,
    }

    #[derive(Deserialize)]
    struct DailyTotal {
        date: String,
        daily_expense: f64,
    }

    #[derive(Deserialize)]
    struct ReferenceOutput {
        status: String,
        predicted_amount: Option<f64>,
        prediction_date: String,
        feature_date: String,
        days_of_history: usize,
        message: Option<String>,
    }

    #[test]
    fn exports_the_expected_gradient_boosting_model_contract() {
        let model_document: serde_json::Value =
            serde_json::from_str(MODEL_JSON).expect("exported model JSON should parse");
        assert_eq!(model_document["estimator"], "GradientBoostingRegressor");
        assert_eq!(model_document["loss"], "huber");
        assert_eq!(model_document["tree_input_dtype"], "float32");
        assert_eq!(model_document["n_estimators"], 300);
        assert_eq!(
            model_document["feature_names"].as_array().unwrap().len(),
            FEATURE_NAMES.len()
        );
        super::model().expect("exported forecast model should validate");
    }

    #[test]
    fn predictions_match_python_reference_features_and_outputs() {
        let fixtures: ReferenceFixtures =
            serde_json::from_str(FIXTURES_JSON).expect("Python fixtures should parse");
        assert_eq!(fixtures.format_version, 1);
        assert_eq!(
            fixtures
                .feature_names
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            FEATURE_NAMES
        );
        assert!(fixtures.numerical_tolerance_rupees > 0.0);

        for case in fixtures.cases {
            let daily_totals = case
                .daily_totals
                .iter()
                .map(|row| (row.date.clone(), row.daily_expense))
                .collect::<Vec<_>>();
            let as_of_date = case.expected.feature_date.as_str();
            let actual = predict(&daily_totals, &case.prediction_date, as_of_date)
                .unwrap_or_else(|error| panic!("{}: {error}", case.name));

            assert_eq!(actual.status, case.expected.status, "{}", case.name);
            assert_eq!(
                actual.prediction_date, case.expected.prediction_date,
                "{}",
                case.name
            );
            assert_eq!(
                actual.feature_date, case.expected.feature_date,
                "{}",
                case.name
            );
            assert_eq!(
                actual.days_of_history, case.expected.days_of_history,
                "{}",
                case.name
            );
            assert_eq!(actual.message, case.expected.message, "{}", case.name);

            match (actual.predicted_amount, case.expected.predicted_amount) {
                (Some(actual), Some(expected)) => assert!(
                    (actual - expected).abs() <= fixtures.numerical_tolerance_rupees,
                    "{}: Rust={actual}, Python={expected}, tolerance={}",
                    case.name,
                    fixtures.numerical_tolerance_rupees
                ),
                (None, None) => {}
                (actual, expected) => panic!(
                    "{}: prediction presence differs, Rust={actual:?}, Python={expected:?}",
                    case.name
                ),
            }

            if let Some(expected_features) = case.features {
                let feature_date = case.expected.feature_date.as_str();
                let prediction_date = case.prediction_date.as_str();
                let feature_set = super::build_features(
                    &daily_totals,
                    super::parse_date(prediction_date).unwrap(),
                )
                .unwrap_or_else(|error| panic!("{} feature builder: {error}", case.name));
                let actual_values = feature_set
                    .values
                    .expect("reference feature row should be available");
                for (index, feature_name) in FEATURE_NAMES.iter().enumerate() {
                    let expected = expected_features
                        .get(*feature_name)
                        .unwrap_or_else(|| panic!("{} lacks {feature_name}", case.name));
                    assert!(
                        (actual_values[index] - expected).abs() <= 0.00001,
                        "{} {feature_name}: Rust={}, Python={expected}",
                        case.name,
                        actual_values[index]
                    );
                }
                assert_eq!(
                    super::format_date(feature_set.feature_date),
                    feature_date,
                    "{}",
                    case.name
                );
            }

            if case.name == "zero_spending" {
                assert!(actual.warning.is_some());
            } else {
                assert_eq!(actual.warning, None, "{}", case.name);
            }
        }
    }

    #[test]
    fn rejects_past_targets_invalid_dates_and_negative_history() {
        assert!(predict(&[], "2025-01-01", "2025-01-02").is_err());
        assert!(predict(&[], "2025-02-30", "2025-01-01").is_err());
        assert!(
            predict(
                &[("2025-01-01".to_owned(), -1.0)],
                "2025-02-01",
                "2025-01-01"
            )
            .is_err()
        );
    }

    #[test]
    fn tomorrow_feature_date_handles_leap_day() {
        assert_eq!(
            super::feature_date_for_prediction("2024-03-01").unwrap(),
            "2024-02-29"
        );
    }
}
