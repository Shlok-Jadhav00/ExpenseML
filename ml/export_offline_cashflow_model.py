"""Export the checked-in Model 3 linear pipeline and deterministic parity fixtures."""

from __future__ import annotations

import json
import sys
from datetime import date, timedelta
from pathlib import Path

import pandas as pd


ROOT = Path(__file__).resolve().parents[1]
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from ml.model3.predictor import load_model_bundle, predict_next_7_days


MODEL_SOURCE = ROOT / "ml" / "model3" / "models" / "cashflow_forecaster.joblib"
OUTPUT_MODEL = ROOT / "frontend" / "src-tauri" / "resources" / "cashflow_model_v1.json"
OUTPUT_FIXTURES = ROOT / "frontend" / "src-tauri" / "resources" / "cashflow_reference_v1.json"


def main() -> None:
    bundle = load_model_bundle(MODEL_SOURCE)
    pipeline = bundle["model"]
    if pipeline is None:
        raise RuntimeError("The checked-in Model 3 bundle does not contain a learned pipeline.")

    scaler = pipeline.named_steps["scale"]
    linear = pipeline.named_steps["model"]
    feature_names = bundle["feature_columns"]

    document = {
        "format_version": 1,
        "model_name": bundle["model_name"],
        "estimator": "Pipeline(StandardScaler,LinearRegression)",
        "horizon_days": int(bundle["horizon_days"]),
        "min_history_days": int(bundle["min_history_days"]),
        "limited_history_days": int(bundle["limited_history_days"]),
        "training_data_type": bundle["training_data_type"],
        "feature_names": feature_names,
        "scaler_mean": scaler.mean_.tolist(),
        "scaler_scale": scaler.scale_.tolist(),
        "linear_coefficients": linear.coef_.tolist(),
        "linear_intercept": float(linear.intercept_),
        "residual_quantiles": bundle["residual_quantiles"],
        "sklearn_version": bundle["sklearn_version"],
    }

    start = date(2026, 1, 1)
    scenarios = [
        ("no_history", 0, "ordinary"),
        ("five_days", 5, "ordinary"),
        ("baseline_14_days", 14, "ordinary"),
        ("constant_28_days", 28, "constant"),
        ("normal_35_days", 35, "ordinary"),
        ("rising_60_days", 60, "rising"),
        ("decreasing_60_days", 60, "decreasing"),
        ("sparse_45_days", 45, "sparse"),
        ("high_spending_45_days", 45, "high"),
        ("zero_spending_35_days", 35, "zero"),
        ("limited_history_89_days", 89, "ordinary"),
        ("long_history_120_days", 120, "mixed"),
    ]

    cases = []
    for name, days, pattern in scenarios:
        rows = []
        for index in range(days):
            if pattern == "zero":
                continue
            day = start + timedelta(days=index)
            if pattern == "sparse" and index % 3 != 0:
                continue
            if pattern == "constant":
                amount = 500.0
            elif pattern == "rising":
                amount = 100.0 + index * 8.0
            elif pattern == "decreasing":
                amount = 700.0 - index * 5.0
            elif pattern == "high":
                amount = 15000.0 if index in (10, 30) else (800.0 + (index % 4) * 100.0)
            elif pattern == "mixed":
                amount = [300.0, 0.0, 900.0, 450.0, 120.0][index % 5]
            else:
                amount = 100.0 + (index % 7) * 30.0
            if amount <= 0:
                continue
            category = ["Food", "Transport", "Shopping", "Entertainment", "Education", "Healthcare", "Bills"][index % 7]
            rows.append({
                "date": day.isoformat(),
                "name": "Reference expense",
                "amount": amount,
                "category": category,
                "account": "Savings",
                "type": "expense",
                "note": None,
            })

        if pattern == "mixed" and rows:
            rows.append({
                "date": (start + timedelta(days=20)).isoformat(),
                "name": "Credit Card Bill Payment",
                "amount": 5000.0,
                "category": "Bills",
                "account": "Savings",
                "type": "expense",
                "note": None,
            })

        forecast_date = (start + timedelta(days=max(days - 1, 0))).isoformat()
        frame = pd.DataFrame(rows, columns=[
            "date", "name", "amount", "category", "account", "type", "note",
        ])
        if frame.empty:
            frame["user_id"] = "single_user"
        else:
            frame["user_id"] = "single_user"
            frame = frame[
                ["user_id", "date", "name", "amount", "category", "account", "type", "note"]
            ]
        result = predict_next_7_days(
            frame if not frame.empty else pd.DataFrame(),
            user_id="single_user",
            forecast_date=forecast_date if days else None,
            bundle=bundle,
        )
        cases.append({
            "name": name,
            "forecast_date": forecast_date if days else None,
            "transactions": rows,
            "expected": result,
        })

    fixture_document = {
        "format_version": 1,
        "numerical_tolerance_rupees": 0.01,
        "cases": cases,
    }

    OUTPUT_MODEL.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT_MODEL.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    OUTPUT_FIXTURES.write_text(json.dumps(fixture_document, indent=2, default=str) + "\n", encoding="utf-8")
    print(f"Wrote {OUTPUT_MODEL}")
    print(f"Wrote {OUTPUT_FIXTURES}")


if __name__ == "__main__":
    main()
