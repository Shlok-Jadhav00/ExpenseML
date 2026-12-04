"""Export the checked-in Model 2 artifact and deterministic Python fixtures."""

from __future__ import annotations

import argparse
import json
import random
from datetime import date, timedelta
from pathlib import Path

import joblib
import numpy as np
import pandas as pd
import sklearn
from sklearn.dummy import DummyRegressor
from sklearn.ensemble import GradientBoostingRegressor

from ml import forecasting_model as reference


ROOT = Path(__file__).resolve().parents[1]
MODEL_PATH = ROOT / "ml" / "expense_forecasting_model.pkl"
FEATURES_PATH = ROOT / "ml" / "expense_forecasting_features.pkl"
DEFAULT_MODEL_OUTPUT = (
    ROOT / "frontend" / "src-tauri" / "resources" / "forecast_model_v1.json"
)
DEFAULT_FIXTURES_OUTPUT = (
    ROOT / "frontend" / "src-tauri" / "resources" / "forecast_reference_v1.json"
)


def load_model() -> tuple[GradientBoostingRegressor, list[str]]:
    model = joblib.load(MODEL_PATH)
    feature_names = joblib.load(FEATURES_PATH)
    if not isinstance(model, GradientBoostingRegressor):
        raise TypeError("The checked-in forecast artifact is not a GradientBoostingRegressor.")
    if feature_names != reference.EXPECTED_FEATURES:
        raise ValueError("The saved forecast feature order has changed.")
    if list(model.feature_names_in_) != feature_names:
        raise ValueError("The estimator feature names do not match the saved feature order.")
    if model.estimators_.ndim != 2 or model.estimators_.shape[1] != 1:
        raise ValueError("Only a single-output GradientBoostingRegressor is supported.")
    if not isinstance(model.init_, DummyRegressor):
        raise ValueError("The forecast model must use its saved constant DummyRegressor init.")
    if model.init_.constant_ is None or np.asarray(model.init_.constant_).size != 1:
        raise ValueError("The saved initial prediction is not a single constant.")
    return model, list(feature_names)


def _check_destinations(paths: list[Path], overwrite: bool) -> None:
    if overwrite:
        return
    existing = [path for path in paths if path.exists()]
    if existing:
        paths_text = ", ".join(str(path) for path in existing)
        raise FileExistsError(
            f"Refusing to overwrite existing forecast exports: {paths_text}. "
            "Pass --overwrite only when intentionally regenerating them."
        )


def _write_json(path: Path, payload: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        json.dumps(payload, separators=(",", ":"), allow_nan=False) + "\n",
        encoding="utf-8",
    )


def export_model(output_path: Path, overwrite: bool = False) -> None:
    _check_destinations([output_path], overwrite)
    model, feature_names = load_model()
    initial_prediction = float(np.asarray(model.init_.constant_).reshape(-1)[0])
    if not np.isfinite(initial_prediction) or not np.isfinite(model.learning_rate):
        raise ValueError("The forecast model contains a non-finite parameter.")

    trees = []
    for estimator in model.estimators_[:, 0]:
        tree = estimator.tree_
        trees.append(
            {
                "children_left": [
                    int(child) if child >= 0 else -1 for child in tree.children_left
                ],
                "children_right": [
                    int(child) if child >= 0 else -1 for child in tree.children_right
                ],
                "feature": [
                    int(feature) if feature >= 0 else -1 for feature in tree.feature
                ],
                "threshold": [float(value) for value in tree.threshold],
                "value": [float(value[0, 0]) for value in tree.value],
            }
        )

    payload = {
        "format_version": 1,
        "estimator": "GradientBoostingRegressor",
        "sklearn_version": sklearn.__version__,
        "loss": model.loss,
        "learning_rate": float(model.learning_rate),
        "base_prediction": initial_prediction,
        "feature_names": feature_names,
        "tree_input_dtype": "float32",
        "training_day_number_min": reference.TRAINING_DAY_NUMBER_MIN,
        "training_day_number_max": reference.TRAINING_DAY_NUMBER_MAX,
        "n_estimators": len(trees),
        "trees": trees,
    }
    _write_json(output_path, payload)


def _daily_frame(
    start: date,
    amounts: list[float],
    offsets: list[int] | None = None,
) -> pd.DataFrame:
    day_offsets = range(len(amounts)) if offsets is None else offsets
    return pd.DataFrame(
        {
            "date": [start + timedelta(days=offset) for offset in day_offsets],
            "daily_expense": amounts,
        }
    )


def _reference_cases() -> list[tuple[str, pd.DataFrame, date]]:
    start = date(2025, 1, 1)
    cases = [
        ("constant_spending", _daily_frame(start, [100.0] * 40), start + timedelta(days=40)),
        ("zero_spending", _daily_frame(start, [0.0] * 40), start + timedelta(days=40)),
        (
            "increasing_spending",
            _daily_frame(start, [80.0 + 5.0 * day for day in range(40)]),
            start + timedelta(days=40),
        ),
        (
            "spiky_spending",
            _daily_frame(
                start,
                [
                    0.0
                    if day % 7 == 0
                    else 1200.0
                    if day % 11 == 0
                    else 170.0 + 30.0 * (day % 5)
                    for day in range(40)
                ],
            ),
            start + timedelta(days=40),
        ),
        (
            "sparse_calendar",
            _daily_frame(start, [125.0, 900.0, 0.0], [0, 13, 39]),
            start + timedelta(days=40),
        ),
        (
            "missing_calendar_day",
            _daily_frame(
                start,
                [100.0 + 2.0 * day for day in range(40) if day != 10],
                [day for day in range(40) if day != 10],
            ),
            start + timedelta(days=40),
        ),
        (
            "future_rows_excluded",
            _daily_frame(start, [90.0 + 17.0 * day for day in range(45)]),
            start + timedelta(days=40),
        ),
        (
            "duplicate_date_aggregated",
            pd.concat(
                [
                    _daily_frame(start, [90.0 + 17.0 * day for day in range(40)]),
                    _daily_frame(start, [150.0, 999999.0], [9, 40]),
                ],
                ignore_index=True,
            ),
            start + timedelta(days=40),
        ),
        (
            "below_minimum_history",
            _daily_frame(start, [100.0] * 28),
            start + timedelta(days=28),
        ),
        (
            "minimum_history",
            _daily_frame(start, [50.0 + 25.0 * day for day in range(29)]),
            start + timedelta(days=29),
        ),
        (
            "leap_day_calendar",
            _daily_frame(
                date(2024, 2, 1),
                [60.0 + 30.0 * (day % 9) for day in range(35)],
            ),
            date(2024, 2, 1) + timedelta(days=35),
        ),
        (
            "outside_training_day_number",
            _daily_frame(
                start,
                [
                    2500.0 if day % 9 == 0 else 900.0 + 40.0 * (day % 6)
                    for day in range(400)
                ],
            ),
            start + timedelta(days=400),
        ),
    ]

    for seed in range(5):
        generator = random.Random(20261201 + seed)
        cases.append(
            (
                f"synthetic_random_{seed}",
                _daily_frame(
                    start,
                    [float(generator.randint(0, 2500)) for _ in range(60)],
                ),
                start + timedelta(days=60),
            )
        )

    cases.append(
        (
            "no_history",
            pd.DataFrame(columns=["date", "daily_expense"]),
            start + timedelta(days=1),
        )
    )
    return cases


def export_reference_fixtures(output_path: Path, overwrite: bool = False) -> None:
    _check_destinations([output_path], overwrite)
    cases = []
    for name, daily_totals, prediction_date in _reference_cases():
        generated = reference.build_forecast_features(daily_totals, prediction_date)
        result = reference.predict_next_day_expense(daily_totals, prediction_date)
        features = None
        if generated.values is not None:
            row = generated.values.iloc[0]
            features = {key: float(row[key]) for key in reference.EXPECTED_FEATURES}

        rows = [
            {
                "date": pd.Timestamp(row.date).date().isoformat(),
                "daily_expense": float(row.daily_expense),
            }
            for row in daily_totals.itertuples(index=False)
        ]
        cases.append(
            {
                "name": name,
                "prediction_date": prediction_date.isoformat(),
                "daily_totals": rows,
                "features": features,
                "expected": {
                    "status": result["status"],
                    "predicted_amount": result["predicted_amount"],
                    "prediction_date": result["prediction_date"].isoformat(),
                    "feature_date": result["feature_date"].isoformat(),
                    "days_of_history": result["days_of_history"],
                    "message": result["message"],
                },
            }
        )

    _write_json(
        output_path,
        {
            "format_version": 1,
            "sklearn_version": sklearn.__version__,
            "feature_names": reference.EXPECTED_FEATURES,
            "numerical_tolerance_rupees": 0.00001,
            "cases": cases,
        },
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model-output", type=Path, default=DEFAULT_MODEL_OUTPUT)
    parser.add_argument(
        "--fixtures-output",
        type=Path,
        default=DEFAULT_FIXTURES_OUTPUT,
    )
    parser.add_argument(
        "--overwrite",
        action="store_true",
        help="replace existing exports intentionally",
    )
    args = parser.parse_args()
    _check_destinations([args.model_output, args.fixtures_output], args.overwrite)
    export_model(args.model_output, overwrite=True)
    export_reference_fixtures(args.fixtures_output, overwrite=True)
    print(f"Exported offline forecast model to {args.model_output}")
    print(f"Exported Python forecast fixtures to {args.fixtures_output}")


if __name__ == "__main__":
    main()
