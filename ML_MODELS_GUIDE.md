# ExpenseML: A Friendly Guide to the Three Models

> **The short version:** one model spots unusually high expenses, one estimates
> tomorrow's spending, and one estimates spending over the next seven days.
> They answer different questions, so their scores and outputs are not
> interchangeable.

## 🗺️ Model map

| Model | Question it answers | Loaded model | Main output |
|---|---|---|---|
| **1 · Anomaly detection** | Is this expense unusually high? | Isolation Forest, with a personal-history rule after enough data | `Normal` or `Anomaly` |
| **2 · Next-day forecast** | How much might be spent on one upcoming day? | Gradient Boosting Regressor | One day's estimated expenses |
| **3 · Seven-day cash-flow forecast** | How much might this user spend over the next week? | Pipeline named “Linear Regression” | Seven-day expense estimate and an illustrative range |

```mermaid
flowchart LR
    A[Expense entered] --> B[Model 1: unusual high spending?]
    C[Daily expense totals] --> D[Model 2: next-day estimate]
    E[One user's transactions] --> F[Clean and summarize history]
    F --> G[Model 3: next 7 days]
```

### 🧭 Quick analogy

- **Model 1 is a smoke alarm:** it points out a possible unusually large
  expense. It does not explain whether the expense was necessary.
- **Model 2 is a one-day weather forecast:** it estimates the next day's
  spending from recent patterns and calendar information.
- **Model 3 is a weekly travel budget estimate:** it looks at one person's
  recent spending and estimates that person's total expenses for the next week.

---

## 🚨 Model 1 — High-expense anomaly detection

**Code:** [`ml/anomaly_model.py`](ml/anomaly_model.py)  
**Saved files:** `ml/anomaly_model.pkl` and `ml/category_stats.pkl`  
**Used by:** `POST /analyze` and expense creation

### What goes in?

An expense amount, its category, and (when available) that user's earlier
expenses in the same category.

### How it works

```text
New expense
    │
    ├── Fewer than 10 usable personal expenses?
    │       └── Global Isolation Forest + high-spending guard
    │
    └── At least 10 usable personal expenses?
            └── Personal modified Z-score rule
```

#### Cold start: the global model

When there is not enough personal history, the model compares the amount with
training statistics for that category. It creates two inputs:

1. The expense amount.
2. The category Z-score: how far the amount is from that category's training
   average, measured in standard-deviation units.

The loaded estimator is an **Isolation Forest**. Imagine a forest that keeps
splitting examples into smaller groups: unusual examples are often separated
with fewer splits. This can find outliers, but it can flag both unusually high
and unusually low values.

ExpenseML therefore adds a high-spending guard. The global result is
`Anomaly` only if **both** conditions are true:

- The Isolation Forest marks the expense as an outlier.
- The category Z-score is above the configured threshold of **1.5**.

This prevents low expenses from being called high-spending anomalies. The
threshold was checked on controlled synthetic validation data; it is not a
universal spending rule.

#### Personal history: the modified Z-score

With at least **10 valid positive expenses in that user's same category**,
ExpenseML uses that person's history instead of the global model:

1. The **median** is used as the typical-spending reference.
2. The **median absolute deviation (MAD)** measures how spread out past
   expenses are.
3. If MAD is zero but history varies, the code tries an IQR-based scale, then
   a standard-deviation fallback. If the history has no usable variation, it
   falls back to the global model.
4. It calculates a modified Z-score and flags only the **upper tail**:
   `modified_z > 3.5`.

**Analogy:** the median is the middle step on a staircase of past expenses.
The modified Z-score measures how many robust “steps” the new expense is above
that middle. An expense far below the middle is not a high-spending anomaly.

### Example

For the global Food baseline, ₹50 is below the category average. Although the
Isolation Forest can see it as an outlier, the high-spending guard makes its
status **Normal**. A sufficiently high amount can still be **Anomaly**.

### Understanding Model 1's scores

| Response field | Meaning |
|---|---|
| `status` | The final classification: `Normal`, `Anomaly`, or `Unknown`. |
| `category_average` | The global category average during cold start; the personal mean when personal scoring is active. |
| `category_zscore` | Global training-data Z-score during cold start; personal modified Z-score during personal scoring. |
| `anomaly_score` | **Different meanings by path:** Isolation Forest decision score globally; signed margin from the `3.5` boundary personally. |

> **Important:** `anomaly_score` is not a probability. Its meaning changes
> between the global and personal scoring paths, so do not compare the two as
> if they were the same scale.

---

## 📅 Model 2 — Experimental next-day expense forecast

**Code:** [`ml/forecasting_model.py`](ml/forecasting_model.py)  
**Saved files:** `ml/expense_forecasting_model.pkl` and
`ml/expense_forecasting_features.pkl`  
**Used by:** `GET /forecast`

### What goes in?

A series of daily expense totals for the authenticated user. Multiple
transactions on one date are added together, and missing calendar days are
filled with zero.

### What does it predict?

The estimated **total expenses for one target day**. It is not a monthly
budget or an account-balance prediction.

### The model's “memory”

The loaded estimator is a **Gradient Boosting Regressor**. Think of it as a
team of small decision-makers: each one learns from patterns the previous
ones did not handle well, and their estimates are combined.

It receives **15 features**:

- Recent spending: previous-day, 2-day, 3-day, 7-day, 14-day, and 28-day lags.
- Rolling averages over 3, 7, 14, and 28 days.
- Calendar details such as weekday, day of month, month, weekend, and day
  number.

The feature names and order are checked against the saved feature artifact.
That is like ensuring every answer on a form goes into the correct labeled
box before submitting it to the model.

```text
Past daily totals ──► lag / rolling / calendar features ──► regressor
                                                               │
                                                               ▼
                                                   next-day expense estimate
```

The feature date is the day **before** the prediction date. Future transaction
data is excluded to avoid giving the model information it would not have at
prediction time. A complete row requires at least **29 inclusive calendar
dates** (the feature date must be 28 days after the first available date).

### Important limitation

This model is marked experimental and was trained on synthetic spending data.
Its forecast is an estimate, not financial advice, and has not been validated
on real-world financial data.

---

## 🗓️ Model 3 — Personalized seven-day cash-flow forecast

**Code:** [`ml/model3/predictor.py`](ml/model3/predictor.py) and
[`backend/model3_service.py`](backend/model3_service.py)  
**Saved file:** `ml/model3/models/cashflow_forecaster.joblib`  
**Used by:** `GET /cashflow-forecast`

### What goes in?

The current user's own transaction history, optionally cut off at a chosen
forecast date. The backend filters the database rows to that user before
passing them to Model 3.

### What does it predict?

The user's **total expenses over the seven calendar days after the forecast
date**. Transfers and credit-card bill repayments are excluded from expenses.
It does **not** predict account balance or money available.

### From transactions to a weekly estimate

1. **Clean:** standardize dates, amounts, transaction types, and categories.
2. **Separate:** keep only the selected user's records.
3. **Summarize:** create daily totals, including zero-spending days.
4. **Build features:** calculate recent totals, averages, trends, category
   spending, income timing, and calendar details.
5. **Estimate:** use a simple baseline when history is limited; otherwise use
   the saved estimator.
6. **Explain:** add observations only when the numbers support them.

The saved estimator is a scikit-learn **Pipeline** whose bundle identifies the
model as **Linear Regression**. A pipeline is like an assembly line: it can
prepare selected features and then pass them into the final estimator. The
bundle uses **36 feature columns**.

### What happens with different history lengths?

| Available daily history | Result |
|---|---|
| Fewer than 7 days | No forecast number; more history is needed. |
| 7 days up to the configured minimum (28 days) | A simple average-times-seven baseline, clearly labeled as low confidence—not the learned model. |
| At least 28 days | Build personal features and use the model or the baseline selected in its bundle. |

The response includes the latest week's expenses for comparison, a
`typical_range` based on stored test residual quantiles, warnings, and
plain-language observations. That range is illustrative, not a guarantee.
When the estimate is projected to month-end, it estimates expenses only—not
income, savings, or account balance.

### What the saved metadata says

The checked-in metadata describes a synthetic-data experiment with **38 users**
and **9,605 training examples**. On its recorded test split, it reports:

| Metric | Recorded value | Plain-language idea |
|---|---:|---|
| MAE | ₹930.58 | Average absolute miss was about ₹931. |
| RMSE | ₹1,249.86 | Larger misses count more heavily; this was about ₹1,250. |
| R² | 0.146 | The model explains only a limited share of variation in that test set. |

These are results from the model's synthetic-data test, **not** a promise of
real-world performance.

---

## 🔍 At-a-glance comparison

| | Model 1 | Model 2 | Model 3 |
|---|---|---|---|
| **Purpose** | Find unusually high individual expenses | Estimate one upcoming day's spending | Estimate total expenses for the next 7 days |
| **Main comparison** | Amount vs category or personal history | Recent daily totals and calendar features | One user's own transaction patterns |
| **Output type** | Label plus scores | Numeric daily estimate | Numeric weekly estimate, range, and observations |
| **Data caveat** | Global training statistics are synthetic | Synthetic and experimental | Synthetic training; test metrics are not real-user guarantees |

## 🎤 Simple presentation script

> “ExpenseML has three different prediction tools. The first is like a smoke
> alarm for unusually high expenses: it starts with a global Isolation Forest
> and switches to a user's category history after ten usable examples. The
> second uses recent daily totals and calendar patterns to estimate one day's
> spending. The third cleans and summarizes one user's transactions, then
> estimates that person's total expenses for the next seven days. The two
> forecasting models are experimental and use synthetic training data, so
> their results are estimates—not financial advice.”

## 🧩 Small glossary

| Term | Simple meaning |
|---|---|
| **Feature** | A piece of information given to a model, such as a recent average or weekday. |
| **Training data** | Examples a model learned patterns from. |
| **Z-score** | A measure of how far a value is from an average or personal reference. |
| **Median** | The middle value after sorting a list. |
| **MAD** | A robust measure of how far values typically spread from the median. |
| **Baseline** | A simple comparison estimate used when there is not enough history for a learned forecast. |
| **Pipeline** | A sequence that prepares inputs and passes them to a model. |

