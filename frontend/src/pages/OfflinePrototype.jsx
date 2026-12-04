import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Database, LoaderCircle, Pencil, Plus, ShieldCheck, Trash2, Wallet, WifiOff, X } from "lucide-react";

const emptyForm = { description: "", amount: "", category: "" };
const isAndroidRuntime = navigator.userAgent.toLowerCase().includes("android");

function formatAmount(amountPaise) {
  return new Intl.NumberFormat("en-IN", {
    style: "currency",
    currency: "INR",
  }).format(amountPaise / 100);
}

function toPaise(amount) {
  const rupees = Number(amount);
  const paise = Math.round(rupees * 100);
  return Number.isFinite(rupees) && paise > 0 && Math.abs(rupees * 100 - paise) < 0.000001
    ? paise
    : null;
}

function inputClassName() {
  return "mt-1.5 w-full rounded-control border border-border-subtle bg-surface-secondary px-3 py-2.5 text-sm text-text-primary placeholder:text-text-secondary focus:border-action-primary focus:outline-none";
}

export default function OfflinePrototype() {
  const [transactions, setTransactions] = useState([]);
  const [cipherVersion, setCipherVersion] = useState("");
  const [keystoreSecurityLevel, setKeystoreSecurityLevel] = useState("");
  const [form, setForm] = useState(emptyForm);
  const [editForm, setEditForm] = useState(emptyForm);
  const [editingId, setEditingId] = useState(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const refreshTransactions = useCallback(async () => {
    const savedTransactions = await invoke("list_prototype_transactions");
    setTransactions(savedTransactions);
  }, []);

  useEffect(() => {
    let active = true;

    async function initialize() {
      try {
        const info = await invoke("initialize_prototype_database");
        if (!active) return;
        setCipherVersion(info.cipher_version);
        setKeystoreSecurityLevel(info.keystore_security_level ?? "unverified");
        const savedTransactions = await invoke("list_prototype_transactions");
        if (active) setTransactions(savedTransactions);
      } catch (reason) {
        if (active) {
          setError(
            typeof reason === "string"
              ? reason
              : "The encrypted local prototype database could not be opened."
          );
        }
      } finally {
        if (active) setLoading(false);
      }
    }

    initialize();
    return () => {
      active = false;
    };
  }, []);

  async function handleAdd(event) {
    event.preventDefault();
    const amountPaise = toPaise(form.amount);
    if (amountPaise === null) {
      setError("Enter a positive amount with up to two decimal places.");
      return;
    }

    setBusy(true);
    setError("");
    try {
      await invoke("add_prototype_transaction", {
        description: form.description,
        amountPaise,
        category: form.category,
      });
      setForm(emptyForm);
      await refreshTransactions();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The sample transaction could not be saved.");
    } finally {
      setBusy(false);
    }
  }

  function beginEdit(transaction) {
    setEditingId(transaction.id);
    setEditForm({
      description: transaction.description,
      amount: (transaction.amount_paise / 100).toFixed(2),
      category: transaction.category,
    });
    setConfirmDeleteId(null);
    setError("");
  }

  async function handleUpdate(event, id) {
    event.preventDefault();
    const amountPaise = toPaise(editForm.amount);
    if (amountPaise === null) {
      setError("Enter a positive amount with up to two decimal places.");
      return;
    }

    setBusy(true);
    setError("");
    try {
      await invoke("update_prototype_transaction", {
        id,
        description: editForm.description,
        amountPaise,
        category: editForm.category,
      });
      setEditingId(null);
      await refreshTransactions();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The sample transaction could not be updated.");
    } finally {
      setBusy(false);
    }
  }

  async function handleDelete(id) {
    setBusy(true);
    setError("");
    try {
      await invoke("delete_prototype_transaction", { id });
      setConfirmDeleteId(null);
      await refreshTransactions();
    } catch (reason) {
      setError(typeof reason === "string" ? reason : "The sample transaction could not be deleted.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <main className="min-h-screen bg-background px-4 py-6 text-text-primary sm:px-6 sm:py-8">
      <div className="mx-auto w-full max-w-5xl">
        <header className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 items-center justify-center rounded-control bg-action-primary text-background">
              <Wallet size={21} strokeWidth={2.2} aria-hidden="true" />
            </div>
            <div>
              <p className="text-sm font-bold tracking-tight">ExpenseML</p>
              <p className="text-xs text-text-secondary">
                {isAndroidRuntime
                  ? "Android Keystore encrypted SQLite prototype"
                  : "Windows encrypted SQLite prototype"}
              </p>
            </div>
          </div>
          <div className="inline-flex items-center gap-2 rounded-badge border border-status-normal/20 bg-status-normal/10 px-3 py-1.5 text-xs font-medium text-status-normal">
            <span className="h-2 w-2 rounded-full bg-status-normal" aria-hidden="true" />
            Native mode
          </div>
        </header>

        <section className="mt-7 rounded-card border border-border-subtle bg-surface p-5 shadow-card sm:p-6">
          <div className="flex flex-wrap items-start justify-between gap-4">
            <div>
              <h1 className="text-lg font-semibold tracking-tight">Local transaction prototype</h1>
              <p className="mt-1 max-w-2xl text-sm text-text-secondary">
                Try adding, editing, and deleting fictional sample transactions. This disposable
                prototype is not for real financial records.
              </p>
            </div>
            <div
              className="flex flex-col items-start gap-1.5"
              aria-live="polite"
            >
              <span className="inline-flex items-center gap-2 rounded-control border border-border-subtle bg-surface-secondary px-3 py-2 text-xs text-text-secondary">
                {loading ? (
                  <LoaderCircle size={15} className="animate-spin text-action-primary" aria-hidden="true" />
                ) : cipherVersion ? (
                  <ShieldCheck size={15} className="text-status-normal" aria-hidden="true" />
                ) : (
                  <WifiOff size={15} className="text-status-warning" aria-hidden="true" />
                )}
                {loading
                  ? "Opening encrypted database…"
                  : cipherVersion
                    ? `SQLCipher ${cipherVersion}`
                    : "Database unavailable"}
              </span>
              {isAndroidRuntime && !loading && (
                <span className="text-xs text-text-secondary">
                  Keystore KeyInfo: {keystoreSecurityLevel.replaceAll("_", " ")}
                </span>
              )}
            </div>
          </div>

          <div className="mt-4 flex items-start gap-3 rounded-control border border-status-warning/20 bg-status-warning/5 p-3.5">
            <Database size={17} className="mt-0.5 shrink-0 text-status-warning" aria-hidden="true" />
            <p className="text-xs leading-5 text-text-secondary">
              Use fictional data only. The database and its{" "}
              {isAndroidRuntime ? "Android Keystore-protected" : "Windows DPAPI-protected"} key
              stay in this app installation’s local data folder; this screen does not connect to a
              backend.
            </p>
          </div>

          {error && (
            <div
              className="mt-4 flex items-start justify-between gap-3 rounded-control border border-status-anomaly/20 bg-status-anomaly/5 px-3.5 py-3 text-sm text-status-anomaly"
              role="alert"
            >
              <span>{error}</span>
              <button
                type="button"
                className="rounded-control p-1 text-status-anomaly hover:bg-status-anomaly/10"
                aria-label="Dismiss error"
                onClick={() => setError("")}
              >
                <X size={16} aria-hidden="true" />
              </button>
            </div>
          )}

          <div className="mt-5 grid gap-5 lg:grid-cols-[minmax(240px,0.8fr)_minmax(0,1.2fr)]">
            <form
              className="rounded-control border border-border-subtle bg-surface-secondary/60 p-4"
              onSubmit={handleAdd}
            >
              <h2 className="text-sm font-semibold">Add a sample transaction</h2>
              <label className="mt-3 block text-xs font-medium text-text-secondary">
                Description
                <input
                  className={inputClassName()}
                  maxLength={120}
                  required
                  value={form.description}
                  onChange={(event) => setForm({ ...form, description: event.target.value })}
                  placeholder="e.g. Sample coffee"
                />
              </label>
              <label className="mt-3 block text-xs font-medium text-text-secondary">
                Amount (INR)
                <input
                  className={inputClassName()}
                  type="number"
                  min="0.01"
                  step="0.01"
                  required
                  value={form.amount}
                  onChange={(event) => setForm({ ...form, amount: event.target.value })}
                  placeholder="0.00"
                />
              </label>
              <label className="mt-3 block text-xs font-medium text-text-secondary">
                Category
                <input
                  className={inputClassName()}
                  maxLength={40}
                  required
                  value={form.category}
                  onChange={(event) => setForm({ ...form, category: event.target.value })}
                  placeholder="e.g. Food"
                />
              </label>
              <button
                type="submit"
                disabled={loading || !cipherVersion || busy}
                className="mt-4 inline-flex min-h-10 w-full items-center justify-center gap-2 rounded-control bg-action-primary px-4 py-2 text-sm font-semibold text-background transition-colors hover:bg-action-primary/90 disabled:cursor-not-allowed disabled:opacity-50"
              >
                <Plus size={16} aria-hidden="true" />
                Add sample
              </button>
            </form>

            <section aria-labelledby="sample-transactions-title">
              <div className="flex items-center justify-between gap-3">
                <h2 id="sample-transactions-title" className="text-sm font-semibold">
                  Sample transactions
                </h2>
                <span className="text-xs text-text-secondary">
                  {transactions.length} {transactions.length === 1 ? "record" : "records"}
                </span>
              </div>

              {loading ? (
                <div className="mt-3 rounded-control border border-border-subtle bg-surface-secondary/50 p-5 text-sm text-text-secondary">
                  Opening local storage…
                </div>
              ) : !cipherVersion ? (
                <div className="mt-3 rounded-control border border-border-subtle bg-surface-secondary/50 p-5 text-sm text-text-secondary">
                  No records are available until the encrypted database opens successfully.
                </div>
              ) : transactions.length === 0 ? (
                <div className="mt-3 rounded-control border border-border-subtle bg-surface-secondary/50 p-5 text-sm text-text-secondary">
                  No samples yet. Add a fictional transaction to test local storage.
                </div>
              ) : (
                <ul className="mt-2 divide-y divide-border-subtle rounded-control border border-border-subtle bg-surface-secondary/40 px-3">
                  {transactions.map((transaction) => (
                    <li key={transaction.id} className="py-3.5">
                      {editingId === transaction.id ? (
                        <form onSubmit={(event) => handleUpdate(event, transaction.id)}>
                          <div className="grid gap-2 sm:grid-cols-3">
                            <label className="text-xs text-text-secondary">
                              Description
                              <input
                                className={inputClassName()}
                                maxLength={120}
                                required
                                value={editForm.description}
                                onChange={(event) =>
                                  setEditForm({ ...editForm, description: event.target.value })
                                }
                              />
                            </label>
                            <label className="text-xs text-text-secondary">
                              Amount (INR)
                              <input
                                className={inputClassName()}
                                type="number"
                                min="0.01"
                                step="0.01"
                                required
                                value={editForm.amount}
                                onChange={(event) =>
                                  setEditForm({ ...editForm, amount: event.target.value })
                                }
                              />
                            </label>
                            <label className="text-xs text-text-secondary">
                              Category
                              <input
                                className={inputClassName()}
                                maxLength={40}
                                required
                                value={editForm.category}
                                onChange={(event) =>
                                  setEditForm({ ...editForm, category: event.target.value })
                                }
                              />
                            </label>
                          </div>
                          <div className="mt-3 flex justify-end gap-2">
                            <button
                              type="button"
                              disabled={busy}
                              className="min-h-9 rounded-control border border-border-subtle px-3 text-xs text-text-secondary hover:bg-surface-secondary disabled:opacity-50"
                              onClick={() => setEditingId(null)}
                            >
                              Cancel
                            </button>
                            <button
                              type="submit"
                              disabled={busy}
                              className="min-h-9 rounded-control bg-action-primary px-3 text-xs font-semibold text-background disabled:opacity-50"
                            >
                              Save
                            </button>
                          </div>
                        </form>
                      ) : (
                        <div className="flex flex-wrap items-center justify-between gap-3">
                          <div className="min-w-0">
                            <p className="truncate text-sm font-medium">{transaction.description}</p>
                            <p className="mt-1 text-xs text-text-secondary">
                              {transaction.category} · {new Date(transaction.created_at).toLocaleString()}
                            </p>
                          </div>
                          <div className="flex items-center gap-2">
                            <span className="font-mono text-sm tabular-nums">
                              {formatAmount(transaction.amount_paise)}
                            </span>
                            <button
                              type="button"
                              disabled={busy}
                              aria-label={`Edit ${transaction.description}`}
                              className="rounded-control p-2 text-text-secondary hover:bg-surface-secondary hover:text-action-primary disabled:opacity-50"
                              onClick={() => beginEdit(transaction)}
                            >
                              <Pencil size={15} aria-hidden="true" />
                            </button>
                            {confirmDeleteId === transaction.id ? (
                              <div className="flex items-center gap-1">
                                <button
                                  type="button"
                                  disabled={busy}
                                  className="min-h-9 rounded-control bg-status-anomaly/10 px-2.5 text-xs font-medium text-status-anomaly hover:bg-status-anomaly/20 disabled:opacity-50"
                                  onClick={() => handleDelete(transaction.id)}
                                >
                                  Delete
                                </button>
                                <button
                                  type="button"
                                  disabled={busy}
                                  aria-label="Cancel delete"
                                  className="rounded-control p-2 text-text-secondary hover:bg-surface-secondary disabled:opacity-50"
                                  onClick={() => setConfirmDeleteId(null)}
                                >
                                  <X size={15} aria-hidden="true" />
                                </button>
                              </div>
                            ) : (
                              <button
                                type="button"
                                disabled={busy}
                                aria-label={`Delete ${transaction.description}`}
                                className="rounded-control p-2 text-text-secondary hover:bg-status-anomaly/10 hover:text-status-anomaly disabled:opacity-50"
                                onClick={() => {
                                  setConfirmDeleteId(transaction.id);
                                  setEditingId(null);
                                }}
                              >
                                <Trash2 size={15} aria-hidden="true" />
                              </button>
                            )}
                          </div>
                        </div>
                      )}
                    </li>
                  ))}
                </ul>
              )}
            </section>
          </div>

          <div className="mt-5 flex items-start gap-2 border-t border-border-subtle pt-4 text-xs leading-5 text-text-secondary">
            <WifiOff size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
            <p>
              Local-only prototype. No account, authentication, web API, Render, or Neon service is used.
            </p>
          </div>
        </section>
      </div>
    </main>
  );
}
