import joblib
import math
from pathlib import Path
from typing import Iterable

import numpy as np
import pandas as pd

# Resolve model files relative to this source file so imports work from any
# working directory.
BASE_DIR = Path(__file__).resolve().parent

# Load the trained Isolation Forest and its matching category statistics once.
# The statistics create the Z-score feature expected by the model.
model = joblib.load(BASE_DIR / "anomaly_model.pkl")
category_stats = joblib.load(BASE_DIR / "category_stats.pkl")

# Require ten usable transactions before switching to a user's own baseline.
PERSONAL_HISTORY_MINIMUM = 10
# Personal anomalies are expenses more than 3.5 modified Z-score units above
# the user's category median.
PERSONAL_MODIFIED_Z_THRESHOLD = 3.5
# Calibrated against the reproducible synthetic training distribution's upper tail.
GLOBAL_HIGH_SPENDING_Z_THRESHOLD = 1.5
# Scaling constant used by the modified Z-score formula.
MODIFIED_Z_CONSTANT = 0.6745


def analyze_expense(
    amount,
    category,
    *,
    high_spending_z_threshold=GLOBAL_HIGH_SPENDING_Z_THRESHOLD,
):
    # A missing category has no compatible training statistics, so it cannot
    # safely be scored.
    if category not in category_stats.index:
        return {
            "status": "Unknown",
            "message": f"No training data available for category: {category}"
        }

    stats = category_stats.loc[category]

    # Calculate how far the amount is from the category's training-data mean.
    # This same value is supplied to the model and used as a high-spending guard.
    category_zscore = (
        amount - stats["category_mean"]
    ) / stats["category_std"]

    # Keep feature names and order aligned with the trained artifact.
    features = pd.DataFrame(
        [[amount, category_zscore]],
        columns=["amount", "category_zscore"]
    )

    # Isolation Forest identifies outliers on either side; the Z-score guard
    # ensures only sufficiently high spending is reported as an anomaly.
    prediction = model.predict(features)[0]
    # The decision-function score is returned for display; status uses the
    # prediction together with the validated upper-tail condition below.
    score = model.decision_function(features)[0]
    is_high_spending_anomaly = (
        prediction == -1 and category_zscore > high_spending_z_threshold
    )

    return {
        "status": "Anomaly" if is_high_spending_anomaly else "Normal",
        "anomaly_score": float(score),
        "category_average": float(stats["category_mean"]),
        "category_zscore": float(category_zscore)
    }


def _global_fallback(
    amount,
    category,
    explanation,
    *,
    high_spending_z_threshold=GLOBAL_HIGH_SPENDING_Z_THRESHOLD,
):
    """Run the fixed training-data baseline with an explicit explanation."""
    # Reuse the global scorer for both insufficient-history and unusable-scale
    # cases, so both fallback paths classify expenses consistently.
    result = analyze_expense(
        amount,
        category,
        high_spending_z_threshold=high_spending_z_threshold,
    )
    # Label the method and explain the meaning of its two different scores.
    existing_message = result.get("message")
    result["scoring_method"] = "global_isolation_forest"
    result["message"] = " ".join(
        part
        for part in (
            explanation,
            "scoring_method=global_isolation_forest; status requires both the "
            "Isolation Forest anomaly signal and category_zscore above the "
            f"validated upper-tail threshold of {high_spending_z_threshold:g}. "
            "anomaly_score is the Isolation Forest decision_function score and "
            "category_zscore is the global training-data Z-score.",
            existing_message,
        )
        if part
    )
    return result


def _usable_history(historical_amounts: Iterable[float]) -> list[float]:
    """Keep only finite, positive numeric historical expense amounts."""
    usable = []
    # Ignore malformed, infinite, missing, and non-positive values so they
    # cannot distort the personal baseline.
    for value in historical_amounts if historical_amounts is not None else ():
        try:
            numeric_value = float(value)
        except (TypeError, ValueError):
            continue
        if math.isfinite(numeric_value) and numeric_value > 0:
            usable.append(numeric_value)
    return usable


def analyze_expense_with_history(
    amount,
    category,
    historical_amounts,
    *,
    minimum_history=PERSONAL_HISTORY_MINIMUM,
    modified_z_threshold=PERSONAL_MODIFIED_Z_THRESHOLD,
    global_high_spending_z_threshold=GLOBAL_HIGH_SPENDING_Z_THRESHOLD,
):
    """Analyze an expense against its category's personal history.

    The returned ``category_zscore`` is a personalized modified Z-score when
    enough variable history exists. In that path, ``anomaly_score`` is a
    decision margin: positive means within the upper-tail threshold and
    negative means beyond it. The global Isolation Forest score is returned
    for fallbacks.
    """
    try:
        numeric_amount = float(amount)
    except (TypeError, ValueError):
        return {
            "status": "Unknown",
            "anomaly_score": None,
            "category_average": None,
            "category_zscore": None,
            "scoring_method": "none",
            "message": "Invalid expense amount; expected a finite positive number.",
        }

    if not math.isfinite(numeric_amount) or numeric_amount <= 0:
        return {
            "status": "Unknown",
            "anomaly_score": None,
            "category_average": None,
            "category_zscore": None,
            "scoring_method": "none",
            "message": "Invalid expense amount; expected a finite positive number.",
        }

    # Normalize and filter history before deciding whether personalization is
    # supported; this is also what makes the 10-record threshold meaningful.
    usable_history = _usable_history(historical_amounts)
    if len(usable_history) < minimum_history:
        return _global_fallback(
            numeric_amount,
            category,
            (
                f"Global baseline used provisionally: {len(usable_history)} usable "
                f"personal {category!r} expense(s) found; {minimum_history} required."
            ),
            high_spending_z_threshold=global_high_spending_z_threshold,
        )

    # Use robust personal statistics: the median anchors typical spending and
    # the median absolute deviation (MAD) measures its spread.
    history = np.asarray(usable_history, dtype=float)
    personal_average = float(np.mean(history))
    median = float(np.median(history))
    mad = float(np.median(np.abs(history - median)))
    scale_method = "MAD"
    scale = mad

    # If MAD is zero but values differ, try IQR and then standard deviation.
    # Constant history has no stable personal scale and falls back globally.
    if scale == 0 and np.ptp(history) > 0:
        first_quartile, third_quartile = np.percentile(history, [25, 75])
        iqr = float(third_quartile - first_quartile)
        if iqr > 0:
            scale = iqr / 1.349
            scale_method = "IQR-derived scale"
        else:
            standard_deviation = float(np.std(history, ddof=1))
            if standard_deviation > 0 and math.isfinite(standard_deviation):
                scale = standard_deviation
                scale_method = "standard-deviation fallback scale"

    # A zero or invalid scale would make the score unusable.
    if scale <= 0 or not math.isfinite(scale):
        return _global_fallback(
            numeric_amount,
            category,
            (
                "Global baseline used: personal history has no usable variation "
                "for a stable personalized scale."
            ),
            high_spending_z_threshold=global_high_spending_z_threshold,
        )

    # Positive scores mean above the personal median; only the upper tail can
    # trigger an anomaly because this product targets unusually high spending.
    modified_z = MODIFIED_Z_CONSTANT * (numeric_amount - median) / scale
    # Positive margin means below the anomaly boundary; negative means above it.
    decision_margin = modified_z_threshold - modified_z
    status = "Anomaly" if modified_z > modified_z_threshold else "Normal"

    return {
        "status": status,
        "anomaly_score": float(decision_margin),
        "category_average": personal_average,
        "category_zscore": float(modified_z),
        "scoring_method": "personal_modified_zscore",
        "message": (
            f"Personal baseline used with {scale_method}; "
            "scoring_method=personal_modified_zscore; category_zscore is a "
            "personalized modified Z-score, and anomaly_score is the "
            "one-sided upper-tail modified-Z threshold margin. Low expenses "
            "are not classified as high-spending anomalies."
        ),
    }


if __name__ == "__main__":
    print(analyze_expense(1500, "Food"))
    print(analyze_expense(200, "Food"))