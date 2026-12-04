"""Export the checked-in IsolationForest artifact for the Android Rust scorer."""

import argparse
import json
from pathlib import Path

import joblib
import sklearn
from sklearn.ensemble import IsolationForest


ROOT = Path(__file__).resolve().parents[1]
MODEL_PATH = ROOT / "ml" / "anomaly_model.pkl"
STATS_PATH = ROOT / "ml" / "category_stats.pkl"
DEFAULT_OUTPUT_PATH = (
    ROOT / "frontend" / "src-tauri" / "resources" / "anomaly_model_v1.json"
)


def export_model(output_path: Path, overwrite: bool = False) -> None:
    if output_path.exists() and not overwrite:
        raise FileExistsError(
            f"Refusing to overwrite existing model export: {output_path}. "
            "Pass --overwrite only when intentionally regenerating it."
        )

    model = joblib.load(MODEL_PATH)
    stats = joblib.load(STATS_PATH)
    if not isinstance(model, IsolationForest):
        raise TypeError("The checked-in anomaly artifact is not an IsolationForest.")
    if list(model.feature_names_in_) != ["amount", "category_zscore"]:
        raise ValueError("The IsolationForest feature order has changed.")

    trees = []
    for estimator, features in zip(
        model.estimators_, model.estimators_features_, strict=True
    ):
        tree = estimator.tree_
        mapped_features = [
            -1 if feature < 0 else int(features[feature])
            for feature in tree.feature
        ]
        trees.append(
            {
                "children_left": tree.children_left.tolist(),
                "children_right": tree.children_right.tolist(),
                "feature": mapped_features,
                "threshold": tree.threshold.tolist(),
                "node_samples": tree.n_node_samples.tolist(),
            }
        )

    payload = {
        "format_version": 1,
        "estimator": "IsolationForest",
        "sklearn_version": sklearn.__version__,
        "feature_names": list(model.feature_names_in_),
        "max_samples": int(model.max_samples_),
        "offset": float(model.offset_),
        "personal_history_minimum": 10,
        "personal_modified_z_threshold": 3.5,
        "global_high_spending_z_threshold": 1.5,
        "modified_z_constant": 0.6745,
        "category_stats": {
            str(category): {
                "category_mean": float(row["category_mean"]),
                "category_std": float(row["category_std"]),
            }
            for category, row in stats.iterrows()
        },
        "trees": trees,
    }

    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(
        json.dumps(payload, separators=(",", ":"), allow_nan=False) + "\n",
        encoding="utf-8",
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT_PATH,
        help="destination for the portable model export",
    )
    parser.add_argument(
        "--overwrite",
        action="store_true",
        help="replace an existing export intentionally",
    )
    args = parser.parse_args()
    export_model(args.output, overwrite=args.overwrite)
    print(f"Exported offline anomaly model to {args.output}")


if __name__ == "__main__":
    main()
