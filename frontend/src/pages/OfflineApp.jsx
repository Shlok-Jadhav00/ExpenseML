import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  BrainCircuit,
  Download,
  LayoutDashboard,
  List,
  LoaderCircle,
  MessageSquare,
  PlusCircle,
  Settings2,
  WifiOff,
  X,
} from "lucide-react";
import { BrowserRouter, Link, Navigate, NavLink, Route, Routes } from "react-router-dom";
import AddTransaction from "./AddTransaction";
import Contact from "./Contact";
import Dashboard from "./Dashboard";
import MLInsights from "./MLInsights";
import TransactionHistory from "./TransactionHistory";
import TopBar from "../components/layout/TopBar";
import { exportLocalTransactionsCsv } from "../lib/api";

const APP_VERSION = "0.1.0";

const navigationItems = [
  { to: "/", label: "Dashboard", icon: LayoutDashboard },
  { to: "/add", label: "Add Transaction", icon: PlusCircle },
  { to: "/history", label: "History", icon: List },
  { to: "/insights", label: "ML Insights", icon: BrainCircuit },
  { to: "/contact", label: "Contact", icon: MessageSquare },
  { to: "/account", label: "Device Settings", icon: Settings2 },
];

function StartupStatus({ error }) {
  return (
    <main className="flex min-h-screen items-center justify-center bg-background px-5 text-text-primary">
      <section className="w-full max-w-md rounded-card border border-border-subtle bg-surface p-6 shadow-card">
        <div className="flex items-center gap-3">
          {error ? (
            <WifiOff className="text-status-warning" size={22} aria-hidden="true" />
          ) : (
            <LoaderCircle
              className="animate-spin text-action-primary"
              size={22}
              aria-hidden="true"
            />
          )}
          <h1 className="text-base font-semibold">
            {error ? "Local database unavailable" : "Opening ExpenseML"}
          </h1>
        </div>
        <p className="mt-3 text-sm leading-6 text-text-secondary" role={error ? "alert" : undefined}>
          {error ||
            "Checking this device’s encrypted database. No account or network connection is used."}
        </p>
      </section>
    </main>
  );
}

function OfflineWorkspace({ databaseInfo }) {
  const [sidebarOpen, setSidebarOpen] = useState(false);

  return (
    <div className="min-h-screen bg-background">
      {sidebarOpen && (
        <button
          type="button"
          className="fixed inset-0 z-30 bg-black/50 lg:hidden"
          aria-label="Close navigation"
          onClick={() => setSidebarOpen(false)}
        />
      )}

      <aside
        style={{ top: "max(env(safe-area-inset-top, 0px), 36px)" }}
        className={`fixed inset-x-0 bottom-0 left-0 z-40 flex w-60 flex-col border-r border-border-subtle bg-surface transition-transform duration-200 lg:translate-x-0 ${
          sidebarOpen ? "translate-x-0" : "-translate-x-full"
        }`}
        aria-label="Main navigation"
      >
        <div className="flex h-16 items-center justify-between border-b border-border-subtle px-5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-8 w-8 items-center justify-center rounded-control bg-action-primary font-bold text-background">
              E
            </div>
            <span className="text-lg font-semibold tracking-tight text-text-primary">
              ExpenseML
            </span>
          </div>
          <button
            type="button"
            className="rounded-control p-1.5 text-text-secondary hover:bg-surface-secondary lg:hidden"
            aria-label="Close navigation"
            onClick={() => setSidebarOpen(false)}
          >
            <X size={20} aria-hidden="true" />
          </button>
        </div>

        <nav className="flex-1 space-y-1 px-3 py-4">
          {navigationItems.map(({ to, label, icon: Icon }) => (
            <NavLink
              key={to}
              to={to}
              end={to === "/"}
              onClick={() => setSidebarOpen(false)}
              className={({ isActive }) =>
                `flex items-center gap-3 rounded-control px-3 py-2.5 text-sm font-medium transition-colors ${
                  isActive
                    ? "bg-action-primary/15 text-action-primary"
                    : "text-text-secondary hover:bg-surface-secondary hover:text-text-primary"
                }`
              }
            >
              <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
              {label}
            </NavLink>
          ))}
        </nav>

        <div className="border-t border-border-subtle px-4 py-4">
          <div className="flex items-start gap-2 rounded-control bg-status-normal/10 p-3 text-xs leading-5 text-status-normal">
            <WifiOff size={15} className="mt-0.5 shrink-0" aria-hidden="true" />
            <div>
              <p className="font-semibold">Stored on this device</p>
              <p className="mt-0.5 text-text-secondary">
                SQLCipher {databaseInfo.cipher_version}
              </p>
            </div>
          </div>
        </div>
      </aside>

      <div className="flex min-h-screen min-w-0 flex-col lg:ml-60">
        <TopBar onMenuToggle={() => setSidebarOpen(true)} />
        <main className="flex-1 overflow-y-auto p-4 md:p-6">
          <Routes>
            <Route path="/" element={<Dashboard />} />
            <Route path="/add" element={<AddTransaction />} />
            <Route path="/history" element={<TransactionHistory />} />
            <Route path="/insights" element={<MLInsights />} />
            <Route path="/contact" element={<Contact />} />
            <Route
              path="/account"
              element={<OfflineSettings databaseInfo={databaseInfo} />}
            />
            <Route path="*" element={<Navigate to="/" replace />} />
          </Routes>
        </main>
      </div>
    </div>
  );
}

function OfflineSettings({ databaseInfo }) {
  const [exporting, setExporting] = useState(false);
  const [exportStatus, setExportStatus] = useState("");
  const [exportError, setExportError] = useState("");

  async function handleExportCsv() {
    setExporting(true);
    setExportStatus("");
    setExportError("");
    try {
      await exportLocalTransactionsCsv();
      setExportStatus("CSV export is ready to share.");
    } catch (err) {
      setExportError(err?.message || "Failed to export transactions.");
    } finally {
      setExporting(false);
    }
  }

  return (
    <div className="mx-auto max-w-2xl space-y-5 pb-12">
      <header>
        <h1 className="text-lg font-semibold text-text-primary">Device settings</h1>
        <p className="mt-1 text-sm text-text-secondary">
          This offline workspace has no ExpenseML account and does not sync data.
        </p>
      </header>

      <section className="rounded-card border border-border-subtle bg-surface p-5 shadow-card">
        <h2 className="text-sm font-semibold text-text-primary">Local storage</h2>
        <dl className="mt-4 grid grid-cols-1 gap-4 sm:grid-cols-3">
          <div>
            <dt className="text-xs text-text-secondary">App version</dt>
            <dd className="mt-1 text-sm font-medium text-text-primary">
              v{APP_VERSION}
            </dd>
          </div>
          <div>
            <dt className="text-xs text-text-secondary">Database encryption</dt>
            <dd className="mt-1 text-sm font-medium text-status-normal">
              SQLCipher {databaseInfo.cipher_version}
            </dd>
          </div>
          <div>
            <dt className="text-xs text-text-secondary">Keystore security level</dt>
            <dd className="mt-1 text-sm font-medium text-text-primary">
              {databaseInfo.keystore_security_level || "Not reported"}
            </dd>
          </div>
        </dl>
        <p className="mt-4 text-xs leading-5 text-text-secondary">
          The Keystore level is reported by Android and may be software-backed.
          This screen does not claim hardware-backed protection.
        </p>
      </section>

      <section className="rounded-card border border-border-subtle bg-surface p-5 shadow-card">
        <h2 className="text-sm font-semibold text-text-primary">Data backup & support</h2>
        <p className="mt-2 text-sm leading-6 text-text-secondary">
          Export your local transactions to CSV for personal backup, or open Contact & Support
          to send feedback or report an issue.
        </p>
        {exportError && (
          <p role="alert" className="mt-3 text-xs font-medium text-status-anomaly">
            {exportError}
          </p>
        )}
        {exportStatus && (
          <p className="mt-3 text-xs font-medium text-status-normal">{exportStatus}</p>
        )}
        <div className="mt-4 flex flex-col gap-2.5 sm:flex-row">
          <button
            type="button"
            onClick={handleExportCsv}
            disabled={exporting}
            className="inline-flex items-center justify-center gap-2 rounded-control border border-border-subtle bg-surface-secondary px-4 py-2.5 text-sm font-medium text-text-primary transition-colors hover:bg-background disabled:opacity-50"
          >
            <Download size={16} aria-hidden="true" />
            {exporting ? "Exporting..." : "Export CSV"}
          </button>
          <Link
            to="/contact"
            className="inline-flex items-center justify-center gap-2 rounded-control bg-action-primary px-4 py-2.5 text-sm font-semibold text-background transition-opacity hover:opacity-90"
          >
            <MessageSquare size={16} aria-hidden="true" />
            Contact & Support
          </Link>
        </div>
      </section>

      <section className="rounded-card border border-border-subtle bg-surface p-5 shadow-card">
        <h2 className="text-sm font-semibold text-text-primary">On-device analysis</h2>
        <p className="mt-2 text-sm leading-6 text-text-secondary">
          The anomaly, next-day forecast, and seven-day cash-flow forecast models
          run locally. Forecast reliability is limited; both forecast models use
          transaction history and do not send financial data over the network.
        </p>
      </section>
    </div>
  );
}

export default function OfflineApp() {
  const [databaseInfo, setDatabaseInfo] = useState(null);
  const [startupError, setStartupError] = useState("");

  useEffect(() => {
    let active = true;
    invoke("initialize_prototype_database")
      .then((info) => {
        if (active) setDatabaseInfo(info);
      })
      .catch((reason) => {
        if (active) {
          setStartupError(
            typeof reason === "string"
              ? reason
              : "The encrypted local database could not be opened."
          );
        }
      });

    return () => {
      active = false;
    };
  }, []);

  if (!databaseInfo) return <StartupStatus error={startupError} />;

  return (
    <BrowserRouter>
      <OfflineWorkspace databaseInfo={databaseInfo} />
    </BrowserRouter>
  );
}
