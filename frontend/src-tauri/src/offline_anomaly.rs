use std::{collections::HashMap, sync::OnceLock};

use serde::{Deserialize, Serialize};

const MODEL_JSON: &str = include_str!("../resources/anomaly_model_v1.json");
pub const MODEL_UNAVAILABLE: &str = "The on-device anomaly model could not be loaded.";
const EULER_GAMMA: f64 = 0.577_215_664_901_532_9;

static MODEL: OnceLock<Result<OfflineModel, ()>> = OnceLock::new();

#[derive(Deserialize)]
struct OfflineModel {
    format_version: u32,
    max_samples: usize,
    offset: f64,
    personal_history_minimum: usize,
    personal_modified_z_threshold: f64,
    global_high_spending_z_threshold: f64,
    modified_z_constant: f64,
    category_stats: HashMap<String, CategoryStats>,
    trees: Vec<IsolationTree>,
}

#[derive(Deserialize)]
struct CategoryStats {
    category_mean: f64,
    category_std: f64,
}

#[derive(Deserialize)]
struct IsolationTree {
    children_left: Vec<i64>,
    children_right: Vec<i64>,
    feature: Vec<i64>,
    threshold: Vec<f64>,
    node_samples: Vec<usize>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ExpenseAnalysis {
    pub status: String,
    pub anomaly_score: Option<f64>,
    pub category_average: Option<f64>,
    pub category_zscore: Option<f64>,
    pub scoring_method: String,
    pub message: String,
}

pub fn analyze_expense(
    amount: f64,
    category: &str,
    historical_amounts: &[f64],
) -> Result<ExpenseAnalysis, &'static str> {
    if !amount.is_finite() || amount <= 0.0 {
        return Ok(unknown_result(
            "Invalid expense amount; expected a finite positive number.",
        ));
    }

    let model = MODEL
        .get_or_init(|| serde_json::from_str(MODEL_JSON).map_err(|_| ()))
        .as_ref()
        .map_err(|_| MODEL_UNAVAILABLE)?;
    if model.format_version != 1 || model.max_samples == 0 || model.trees.is_empty() {
        return Err(MODEL_UNAVAILABLE);
    }

    let usable_history = historical_amounts
        .iter()
        .copied()
        .filter(|value| value.is_finite() && *value > 0.0)
        .collect::<Vec<_>>();

    if usable_history.len() >= model.personal_history_minimum {
        if let Some(result) = personal_result(amount, &usable_history, model) {
            return Ok(result);
        }
        return global_result(
            amount,
            category,
            model,
            "Global baseline used: personal history has no usable variation for a stable personalized scale.",
        );
    }

    global_result(
        amount,
        category,
        model,
        &format!(
            "Global baseline used provisionally: {} usable personal '{}' expense(s) found; {} required.",
            usable_history.len(),
            category,
            model.personal_history_minimum
        ),
    )
}

fn personal_result(amount: f64, history: &[f64], model: &OfflineModel) -> Option<ExpenseAnalysis> {
    let mean = history.iter().sum::<f64>() / history.len() as f64;
    let history_median = median(history);
    let deviations = history
        .iter()
        .map(|value| (value - history_median).abs())
        .collect::<Vec<_>>();
    let mad = median(&deviations);
    let mut scale = mad;
    let mut scale_method = "MAD";

    if scale == 0.0 {
        let minimum = history.iter().copied().fold(f64::INFINITY, f64::min);
        let maximum = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if maximum > minimum {
            let mut sorted = history.to_vec();
            sorted.sort_by(f64::total_cmp);
            let iqr = quantile(&sorted, 0.75) - quantile(&sorted, 0.25);
            if iqr > 0.0 {
                scale = iqr / 1.349;
                scale_method = "IQR-derived scale";
            } else {
                let squared_deviations = history
                    .iter()
                    .map(|value| (value - mean).powi(2))
                    .sum::<f64>();
                let standard_deviation = (squared_deviations / (history.len() - 1) as f64).sqrt();
                if standard_deviation > 0.0 && standard_deviation.is_finite() {
                    scale = standard_deviation;
                    scale_method = "standard-deviation fallback scale";
                }
            }
        }
    }

    if scale <= 0.0 || !scale.is_finite() {
        return None;
    }

    let modified_z = model.modified_z_constant * (amount - history_median) / scale;
    let decision_margin = model.personal_modified_z_threshold - modified_z;
    Some(ExpenseAnalysis {
        status: if modified_z > model.personal_modified_z_threshold {
            "Anomaly".to_owned()
        } else {
            "Normal".to_owned()
        },
        anomaly_score: Some(decision_margin),
        category_average: Some(mean),
        category_zscore: Some(modified_z),
        scoring_method: "personal_modified_zscore".to_owned(),
        message: format!(
            "Personal baseline used with {scale_method}; scoring_method=personal_modified_zscore; category_zscore is a personalized modified Z-score, and anomaly_score is the one-sided upper-tail modified-Z threshold margin. Low expenses are not classified as high-spending anomalies."
        ),
    })
}

fn global_result(
    amount: f64,
    category: &str,
    model: &OfflineModel,
    explanation: &str,
) -> Result<ExpenseAnalysis, &'static str> {
    let Some(stats) = model.category_stats.get(category) else {
        return Ok(ExpenseAnalysis {
            message: format!(
                "{explanation} scoring_method=global_isolation_forest; status requires both the Isolation Forest anomaly signal and category_zscore above the validated upper-tail threshold of {}. anomaly_score is the Isolation Forest decision_function score and category_zscore is the global training-data Z-score. No training data available for category: {category}",
                model.global_high_spending_z_threshold
            ),
            anomaly_score: None,
            category_average: None,
            category_zscore: None,
            scoring_method: "global_isolation_forest".to_owned(),
            status: "Unknown".to_owned(),
        });
    };

    if !stats.category_std.is_finite() || stats.category_std <= 0.0 {
        return Err(MODEL_UNAVAILABLE);
    }
    let category_zscore = (amount - stats.category_mean) / stats.category_std;
    let anomaly_score =
        isolation_forest_decision(model, amount as f32 as f64, category_zscore as f32 as f64)?;
    let is_high_spending_anomaly =
        anomaly_score < 0.0 && category_zscore > model.global_high_spending_z_threshold;
    let existing_message = format!(
        "scoring_method=global_isolation_forest; status requires both the Isolation Forest anomaly signal and category_zscore above the validated upper-tail threshold of {}. anomaly_score is the Isolation Forest decision_function score and category_zscore is the global training-data Z-score.",
        model.global_high_spending_z_threshold
    );

    Ok(ExpenseAnalysis {
        status: if is_high_spending_anomaly {
            "Anomaly".to_owned()
        } else {
            "Normal".to_owned()
        },
        anomaly_score: Some(anomaly_score),
        category_average: Some(stats.category_mean),
        category_zscore: Some(category_zscore),
        scoring_method: "global_isolation_forest".to_owned(),
        message: format!("{explanation} {existing_message}"),
    })
}

fn isolation_forest_decision(
    model: &OfflineModel,
    amount: f64,
    category_zscore: f64,
) -> Result<f64, &'static str> {
    let features = [amount as f32, category_zscore as f32];
    let mut total_depth = 0.0_f32;

    for tree in &model.trees {
        let node_count = tree.children_left.len();
        if tree.children_right.len() != node_count
            || tree.feature.len() != node_count
            || tree.threshold.len() != node_count
            || tree.node_samples.len() != node_count
        {
            return Err(MODEL_UNAVAILABLE);
        }

        let mut node_index = 0_usize;
        let mut depth = 0_usize;
        loop {
            let left = *tree
                .children_left
                .get(node_index)
                .ok_or(MODEL_UNAVAILABLE)?;
            let right = *tree
                .children_right
                .get(node_index)
                .ok_or(MODEL_UNAVAILABLE)?;
            if left < 0 || right < 0 {
                break;
            }

            let feature_index = *tree.feature.get(node_index).ok_or(MODEL_UNAVAILABLE)? as usize;
            let threshold = *tree.threshold.get(node_index).ok_or(MODEL_UNAVAILABLE)?;
            let value = *features.get(feature_index).ok_or(MODEL_UNAVAILABLE)?;
            node_index = if value as f64 <= threshold {
                left as usize
            } else {
                right as usize
            };
            depth += 1;
        }

        let leaf_samples = *tree.node_samples.get(node_index).ok_or(MODEL_UNAVAILABLE)?;
        let path_length = depth as f64 + average_path_length(leaf_samples);
        total_depth = (total_depth as f64 + path_length) as f32;
    }

    let denominator = model.trees.len() as f64 * average_path_length(model.max_samples);
    if denominator == 0.0 {
        return Err(MODEL_UNAVAILABLE);
    }
    let score_samples = -2.0_f64.powf(-(total_depth as f64) / denominator);
    Ok(score_samples - model.offset)
}

fn average_path_length(sample_count: usize) -> f64 {
    match sample_count {
        0 | 1 => 0.0,
        2 => 1.0,
        count => {
            let count = count as f64;
            2.0 * ((count - 1.0).ln() + EULER_GAMMA) - 2.0 * (count - 1.0) / count
        }
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    quantile(&sorted, 0.5)
}

fn quantile(sorted: &[f64], probability: f64) -> f64 {
    let index = (sorted.len() - 1) as f64 * probability;
    let lower = index.floor() as usize;
    let upper = index.ceil() as usize;
    let weight = index - lower as f64;
    sorted[lower] * (1.0 - weight) + sorted[upper] * weight
}

fn unknown_result(message: &str) -> ExpenseAnalysis {
    ExpenseAnalysis {
        status: "Unknown".to_owned(),
        anomaly_score: None,
        category_average: None,
        category_zscore: None,
        scoring_method: "none".to_owned(),
        message: message.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::analyze_expense;

    fn close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("score should be present");
        assert!(
            (actual - expected).abs() <= 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn global_isolation_forest_matches_python_reference() {
        let anomaly = analyze_expense(1500.0, "Food", &[]).expect("model should load");
        assert_eq!(anomaly.status, "Anomaly");
        close(anomaly.anomaly_score, -0.042354079970890024);
        close(anomaly.category_average, 303.10791366906477);
        close(anomaly.category_zscore, 10.37812921682013);

        let ordinary = analyze_expense(200.0, "Food", &[]).expect("model should load");
        assert_eq!(ordinary.status, "Normal");
        close(ordinary.anomaly_score, 0.10136731312141006);
        close(ordinary.category_zscore, -0.8940382040744983);
    }

    #[test]
    fn ten_expenses_select_personal_modified_z_and_nine_use_global_fallback() {
        let history = [
            100.0, 110.0, 120.0, 130.0, 140.0, 150.0, 160.0, 170.0, 180.0, 190.0,
        ];
        let personal =
            analyze_expense(300.0, "Food", &history).expect("personal analysis should succeed");
        assert_eq!(personal.status, "Anomaly");
        assert_eq!(personal.scoring_method, "personal_modified_zscore");
        close(personal.anomaly_score, -0.6818999999999997);
        close(personal.category_average, 145.0);
        close(personal.category_zscore, 4.1819);

        let fallback =
            analyze_expense(300.0, "Food", &history[..9]).expect("global fallback should succeed");
        assert_eq!(fallback.status, "Normal");
        assert_eq!(fallback.scoring_method, "global_isolation_forest");
        close(fallback.anomaly_score, 0.09351283042453423);
        close(fallback.category_zscore, -0.026948402467219235);
    }

    #[test]
    fn personal_scale_fallbacks_match_python_reference() {
        let iqr_history = [
            100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 110.0, 120.0, 130.0, 140.0,
        ];
        let iqr =
            analyze_expense(300.0, "Food", &iqr_history).expect("IQR fallback should succeed");
        assert_eq!(iqr.status, "Anomaly");
        close(iqr.anomaly_score, -6.898862857142857);
        close(iqr.category_zscore, 10.398862857142857);

        let std_history = [
            100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 100.0, 110.0, 120.0,
        ];
        let standard_deviation = analyze_expense(300.0, "Food", &std_history)
            .expect("standard deviation fallback should succeed");
        assert_eq!(standard_deviation.status, "Anomaly");
        close(standard_deviation.anomaly_score, -16.48670838820445);
        close(standard_deviation.category_zscore, 19.98670838820445);
    }

    #[test]
    fn constant_history_uses_global_model_and_unknown_category_stays_unknown() {
        let constant = analyze_expense(300.0, "Food", &[100.0; 10])
            .expect("constant history fallback should succeed");
        assert_eq!(constant.scoring_method, "global_isolation_forest");
        close(constant.anomaly_score, 0.09351283042453423);

        let unknown =
            analyze_expense(300.0, "Unlisted", &[]).expect("unknown category should be handled");
        assert_eq!(unknown.status, "Unknown");
        assert_eq!(unknown.anomaly_score, None);
    }
}
