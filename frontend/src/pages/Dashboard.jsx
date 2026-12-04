import { useState, useEffect, useMemo } from "react";
import { useNavigate } from "react-router-dom";
import {
  Wallet,
  CalendarRange,
  ShieldAlert,
  TrendingUp,
  ArrowRight,
} from "lucide-react";
import {
  fetchTransactions,
  fetchLocalDashboardSummary,
  getForecast,
  getCashflowForecast,
} from "../lib/api";
import { formatCurrency, formatDate, getLocalTodayISO } from "../lib/formatters";
import { isAndroidOfflineRuntime } from "../lib/runtime";
import MetricCard from "../components/ui/MetricCard";
import AnomalyBadge from "../components/ui/AnomalyBadge";
import CategoryPill from "../components/ui/CategoryPill";
import LoadingSpinner from "../components/ui/LoadingSpinner";
import EmptyState from "../components/ui/EmptyState";
import ErrorBanner from "../components/ui/ErrorBanner";
import CategoryDonut from "../components/charts/CategoryDonut";
import SpendingTrend from "../components/charts/SpendingTrend";

export default function Dashboard() {
  const isOffline = isAndroidOfflineRuntime();
  const navigate = useNavigate();
  const [transactions, setTransactions] = useState([]);
  const [totalCount, setTotalCount] = useState(0);
  const [dashboardSummary, setDashboardSummary] = useState(null);
  const [forecast, setForecast] = useState(null);
  const [forecastError, setForecastError] = useState(null);
  const [cashflowForecast, setCashflowForecast] = useState(null);
  const [cashflowForecastError, setCashflowForecastError] = useState(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(null);

  async function loadData() {
    setLoading(true);
    setError(null);
    try {
      const forecastRequest = isOffline
        ? getForecast()
            .then((data) => ({ data, error: null }))
            .catch((err) => ({ data: null, error: err.message }))
        : getForecast()
            .catch(() => null)
            .then((data) => ({ data, error: null }));
      const cashflowRequest = isOffline
        ? getCashflowForecast()
            .then((data) => ({ data, error: null }))
            .catch((err) => ({ data: null, error: err.message }))
        : Promise.resolve({ data: null, error: null });
      const summaryRequest = isOffline ? fetchLocalDashboardSummary() : Promise.resolve(null);
      const [txData, forecastResult, cashflowResult, summary] = await Promise.all([
        fetchTransactions({ limit: 500 }),
        forecastRequest,
        cashflowRequest,
        summaryRequest,
      ]);
      setTransactions(txData.transactions);
      setTotalCount(txData.count);
      setDashboardSummary(summary);
      setForecast(forecastResult.data);
      setForecastError(forecastResult.error);
      setCashflowForecast(cashflowResult.data);
      setCashflowForecastError(cashflowResult.error);
    } catch (err) {
      setError(err.message);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    loadData();
  }, []);

  /* ── Computed metrics from real data ── */
  const metrics = useMemo(() => {
    const expenses = transactions.filter((t) => t.type === "expense");
    const totalExpenses = dashboardSummary?.total_expenses ??
      expenses.reduce((sum, t) => sum + t.amount, 0);
    const totalIncome = dashboardSummary?.total_income ??
      transactions
        .filter((t) => t.type === "income")
        .reduce((sum, t) => sum + t.amount, 0);
    const currentMonth = getLocalTodayISO().slice(0, 7);
    const monthlyExpenses = dashboardSummary?.monthly_expenses ??
      expenses
        .filter((t) => t.date.slice(0, 7) === currentMonth)
        .reduce((sum, t) => sum + t.amount, 0);
    const monthlyIncome = dashboardSummary?.monthly_income ??
      transactions
        .filter((t) => t.type === "income" && t.date.slice(0, 7) === currentMonth)
        .reduce((sum, t) => sum + t.amount, 0);

    const anomalies = transactions.filter(
      (t) => t.anomaly_status === "Anomaly"
    );

    /* Category breakdown for donut chart */
    const categoryMap = {};
    expenses.forEach((t) => {
      categoryMap[t.category] = (categoryMap[t.category] || 0) + t.amount;
    });
    const categoryData = dashboardSummary
      ? dashboardSummary.categories.map(({ name, value }) => ({ name, value }))
      : Object.entries(categoryMap)
          .map(([name, value]) => ({ name, value }))
          .sort((a, b) => b.value - a.value);

    /* Daily aggregates for spending trend (last 30 days) */
    const thirtyDaysAgo = new Date(`${getLocalTodayISO()}T00:00:00`);
    thirtyDaysAgo.setDate(thirtyDaysAgo.getDate() - 29);
    const trendStart = [
      thirtyDaysAgo.getFullYear(),
      String(thirtyDaysAgo.getMonth() + 1).padStart(2, "0"),
      String(thirtyDaysAgo.getDate()).padStart(2, "0"),
    ].join("-");
    const dailyMap = {};
    expenses
      .filter((t) => t.date >= trendStart)
      .forEach((t) => {
        dailyMap[t.date] = (dailyMap[t.date] || 0) + t.amount;
      });
    const trendData = dashboardSummary
      ? dashboardSummary.trend_data
      : Object.entries(dailyMap)
          .map(([date, amount]) => ({ date, amount }))
          .sort((a, b) => a.date.localeCompare(b.date));

    return {
      totalExpenses,
      totalIncome,
      monthlyExpenses,
      monthlyIncome,
      anomalies,
      anomalyCount: dashboardSummary?.anomaly_count ?? anomalies.length,
      categoryData,
      trendData,
      recent: transactions.slice(0, 5),
    };
  }, [transactions, dashboardSummary]);

  /* ── Loading state ── */
  if (loading) {
    return (
      <div className="space-y-6">
        <LoadingSpinner variant="cards" />
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
          <div className="animate-skeleton h-72 rounded-card" />
          <div className="animate-skeleton h-72 rounded-card" />
        </div>
      </div>
    );
  }

  /* ── Error state ── */
  if (error) {
    return <ErrorBanner message={error} onRetry={loadData} />;
  }

  /* ── Empty state ── */
  if (transactions.length === 0) {
    return (
      <EmptyState
        title="No transactions recorded yet"
        message={
          isOffline
            ? "Add your first transaction to see your spending totals, categories, and recent activity."
            : "Add your first expense to unlock AI-powered insights, anomaly detection, and spending forecasts."
        }
        actionLabel="Add Your First Expense"
        onAction={() => navigate("/add")}
      />
    );
  }

  /* ── Forecast card badge ── */
  const forecastBadge = forecastError
    ? {
        label: "Unavailable",
        className: "bg-surface-secondary text-text-secondary",
      }
    : forecast && forecast.status === "OK"
      ? {
          label: "Experimental",
          className: "bg-status-warning/15 text-status-warning",
        }
      : {
          label: forecast?.status === "Insufficient Data" ? "Awaiting Data" : "Unavailable",
          className: "bg-surface-secondary text-text-secondary",
        };

  return (
    <div className="space-y-6">
      {/* ── Metric Cards ── */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-5 gap-4">
        <MetricCard
          title="Total Expenses"
          value={formatCurrency(metrics.totalExpenses)}
          icon={Wallet}
          subtitle={`${dashboardSummary?.total_count ?? totalCount} transaction${(dashboardSummary?.total_count ?? totalCount) !== 1 ? "s" : ""} · ${formatCurrency(metrics.totalIncome)} income kept separate`}
        />
        <MetricCard
          title="This Month"
          value={formatCurrency(metrics.monthlyExpenses)}
          icon={CalendarRange}
          subtitle={`Current month · ${formatCurrency(metrics.monthlyIncome)} income`}
        />
        <MetricCard
          title="Anomalies Flagged"
          value={String(metrics.anomalyCount)}
          icon={ShieldAlert}
          subtitle={
            isOffline
              ? metrics.anomalyCount > 0
                ? "Flagged by the on-device model"
                : "No high-spending anomalies flagged"
              : metrics.anomalyCount > 0
                ? "Unusual spending detected"
                : "Great spending discipline!"
          }
        />
        <MetricCard
          title="Tomorrow's Forecast"
          value={
            forecast && forecast.status === "OK"
              ? formatCurrency(forecast.predicted_amount)
              : "—"
          }
          icon={TrendingUp}
          badge={forecastBadge}
          subtitle={
            forecastError
              ? "Open ML Insights to retry the local forecast."
              : forecast && forecast.status === "Insufficient Data"
              ? forecast.message
              : forecast && forecast.status === "OK"
                ? `Based on ${forecast.days_of_history} days of history`
                : null
          }
        />
        {isOffline && (
          <MetricCard
            title="Seven-Day Forecast"
            value={
              cashflowForecast &&
              (cashflowForecast.status === "ok" ||
                cashflowForecast.status === "baseline_only") &&
              cashflowForecast.predicted_expense_next_7_days != null
                ? formatCurrency(cashflowForecast.predicted_expense_next_7_days)
                : "—"
            }
            icon={TrendingUp}
            badge={
              cashflowForecastError
                ? { label: "Unavailable", className: "bg-surface-secondary text-text-secondary" }
                : cashflowForecast?.status === "ok"
                  ? { label: "Experimental", className: "bg-status-warning/15 text-status-warning" }
                  : { label: cashflowForecast?.status === "baseline_only" ? "Baseline" : "Awaiting Data", className: "bg-surface-secondary text-text-secondary" }
            }
            subtitle={
              cashflowForecastError
                ? "Open ML Insights to retry."
                : cashflowForecast?.message ||
                  (cashflowForecast?.history_days != null
                    ? `Based on ${cashflowForecast.history_days} days of history`
                    : "Waiting for local history")
            }
          />
        )}
      </div>

      {/* ── Charts + Recent ── */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        {/* Category Breakdown */}
        <div className="rounded-card bg-surface border border-border-subtle shadow-card p-5">
          <h2 className="text-sm font-semibold text-text-primary mb-4">
            Category Breakdown
          </h2>
          {metrics.categoryData.length > 0 ? (
            <CategoryDonut data={metrics.categoryData} />
          ) : (
            <p className="text-sm text-text-secondary py-8 text-center">
              No expense data to display
            </p>
          )}
        </div>

        {/* Recent Transactions */}
        <div className="rounded-card bg-surface border border-border-subtle shadow-card p-5">
          <div className="flex items-center justify-between mb-4">
            <h2 className="text-sm font-semibold text-text-primary">
              Recent Transactions
            </h2>
            <button
              onClick={() => navigate("/history")}
              className="text-xs text-action-primary hover:text-action-primary/80 font-medium inline-flex items-center gap-1 transition-colors"
            >
              View All <ArrowRight size={12} />
            </button>
          </div>
          <div className="space-y-3">
            {metrics.recent.map((tx) => (
              <div
                key={tx.id}
                className="flex items-center justify-between py-2 border-b border-border-subtle last:border-0"
              >
                <div className="flex items-center gap-3 min-w-0">
                  <CategoryPill category={tx.category} />
                  <div className="min-w-0">
                    <p className="text-sm text-text-primary truncate">
                      {tx.name}
                    </p>
                    <p className="text-xs text-text-secondary">
                      {formatDate(tx.date)}
                    </p>
                  </div>
                </div>
                <div className="flex items-center gap-3 shrink-0">
                  <span className="text-sm font-mono font-semibold text-text-primary">
                    {formatCurrency(tx.amount)}
                  </span>
                  <AnomalyBadge status={tx.anomaly_status} />
                </div>
              </div>
            ))}
          </div>
        </div>
      </div>

      {/* ── Spending Trend + Anomaly Highlights ── */}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6">
        {/* Spending Trend */}
        <div className="rounded-card bg-surface border border-border-subtle shadow-card p-5">
          <h2 className="text-sm font-semibold text-text-primary mb-4">
            Spending Trend (30 Days)
          </h2>
          {metrics.trendData.length > 0 ? (
            <SpendingTrend data={metrics.trendData} />
          ) : (
            <p className="text-sm text-text-secondary py-8 text-center">
              Not enough data for trend analysis
            </p>
          )}
        </div>

        {/* Anomaly Highlights */}
        <div className="rounded-card bg-surface border border-border-subtle shadow-card p-5">
          <h2 className="text-sm font-semibold text-text-primary mb-4">
            Anomaly Highlights
          </h2>
          {metrics.anomalies.length > 0 ? (
            <div className="space-y-3 max-h-64 overflow-y-auto">
              {metrics.anomalies.map((tx) => (
                <div
                  key={tx.id}
                  className="flex items-center justify-between py-2 px-3 rounded-control bg-status-anomaly/5 border border-status-anomaly/10"
                >
                  <div className="min-w-0">
                    <p className="text-sm text-text-primary truncate">
                      {tx.name}
                    </p>
                    <p className="text-xs text-text-secondary">
                      {tx.category} · {formatDate(tx.date)}
                    </p>
                  </div>
                  <div className="flex items-center gap-2 shrink-0">
                    <span className="text-sm font-mono font-semibold text-status-anomaly">
                      {formatCurrency(tx.amount)}
                    </span>
                    {tx.anomaly_score != null && (
                      <span className="text-xs font-mono text-text-secondary">
                        Score: {tx.anomaly_score.toFixed(3)}
                      </span>
                    )}
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <div className="py-8 text-center">
              <p className="text-sm text-text-secondary">
                No anomalous expenses detected. Great spending discipline!
              </p>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
