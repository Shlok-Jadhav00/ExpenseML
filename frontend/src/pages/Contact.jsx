import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Check, Copy, Mail, ShieldCheck, Wifi } from "lucide-react";
import { isAndroidOfflineRuntime } from "../lib/runtime";

const SUPPORT_EMAIL = (
  import.meta.env.VITE_SUPPORT_EMAIL || "shlokjadhav3104@gmail.com"
).trim();

const REQUEST_TYPES = [
  { value: "Feature Request", label: "Feature Request" },
  { value: "Feedback", label: "General Feedback" },
  { value: "Complaint", label: "Complaint / Bug Report" },
];

export default function Contact() {
  const [requestType, setRequestType] = useState("Feature Request");
  const [subject, setSubject] = useState("");
  const [message, setMessage] = useState("");
  const [replyEmail, setReplyEmail] = useState("");
  const [copied, setCopied] = useState(false);
  const [statusMessage, setStatusMessage] = useState("");
  const [errorMessage, setErrorMessage] = useState("");

  function buildFormattedBody() {
    const lines = [
      `Type: ${requestType}`,
      `App: ExpenseML Android (v0.1.0)`,
    ];
    if (replyEmail.trim()) {
      lines.push(`Reply Email: ${replyEmail.trim()}`);
    }
    lines.push("", message.trim());
    return lines.join("\n");
  }

  function validateForm() {
    if (!subject.trim()) {
      setErrorMessage("Please enter a short subject.");
      return false;
    }
    if (!message.trim()) {
      setErrorMessage("Please enter your request, feedback, or complaint.");
      return false;
    }
    setErrorMessage("");
    return true;
  }

  async function handleOpenEmail(event) {
    event.preventDefault();
    setStatusMessage("");
    if (!validateForm()) return;

    if (!SUPPORT_EMAIL) {
      setErrorMessage(
        "Support email is not configured in this build yet. You can copy your message below."
      );
      return;
    }

    const emailSubject = `[ExpenseML ${requestType}] ${subject.trim()}`;
    const emailBody = buildFormattedBody();
    const mailtoUrl = `mailto:${SUPPORT_EMAIL}?subject=${encodeURIComponent(
      emailSubject
    )}&body=${encodeURIComponent(emailBody)}`;

    if (isAndroidOfflineRuntime()) {
      try {
        await invoke("open_mailto_draft", { mailtoUrl });
        setStatusMessage(
          "Your email app was opened with your draft. Sending requires an internet connection and happens inside your email app."
        );
      } catch (err) {
        setErrorMessage(
          typeof err === "string"
            ? err
            : err?.message || "Could not open an email app. Please use Copy Message instead."
        );
      }
      return;
    }

    window.location.href = mailtoUrl;
    setStatusMessage(
      "If an email app is available on this device, it will open with your draft. Sending requires an internet connection and happens inside your email app."
    );
  }
  async function handleCopyMessage() {
    setStatusMessage("");
    if (!validateForm()) return;

    const fullText = `Subject: [ExpenseML ${requestType}] ${subject.trim()}\n\n${buildFormattedBody()}`;
    try {
      await navigator.clipboard.writeText(fullText);
      setCopied(true);
      setStatusMessage("Message copied to clipboard.");
      setTimeout(() => setCopied(false), 2500);
    } catch {
      setErrorMessage("Could not copy automatically. Please select and copy your message manually.");
    }
  }

  const inputClass =
    "w-full rounded-control border border-border-subtle bg-surface-secondary px-3 py-2.5 text-sm text-text-primary placeholder:text-text-secondary/60 focus:outline-none focus:ring-2 focus:ring-focus-ring";

  return (
    <div className="mx-auto max-w-2xl space-y-5 pb-12">
      <header>
        <h1 className="text-lg font-semibold text-text-primary">Contact & Support</h1>
        <p className="mt-1 text-sm text-text-secondary">
          Send a feature request, general feedback, or report an issue.
        </p>
      </header>

      <section className="rounded-card border border-border-subtle bg-surface p-5 shadow-card">
        <div className="flex items-start gap-3">
          <ShieldCheck
            size={18}
            className="mt-0.5 shrink-0 text-status-normal"
            aria-hidden="true"
          />
          <div className="space-y-1 text-xs leading-5 text-text-secondary">
            <p className="font-semibold text-text-primary">Privacy Notice</p>
            <p>
              Your transactions, balances, and local encrypted database are{" "}
              <span className="font-medium text-text-primary">never</span> attached or
              transmitted. Only the fields you enter below are included in your draft.
            </p>
          </div>
        </div>
      </section>

      <form
        onSubmit={handleOpenEmail}
        className="space-y-4 rounded-card border border-border-subtle bg-surface p-5 shadow-card"
      >
        <div>
          <label
            htmlFor="contact-type"
            className="mb-1.5 block text-xs font-medium text-text-secondary"
          >
            Category
          </label>
          <select
            id="contact-type"
            value={requestType}
            onChange={(e) => setRequestType(e.target.value)}
            className={inputClass}
          >
            {REQUEST_TYPES.map((item) => (
              <option key={item.value} value={item.value}>
                {item.label}
              </option>
            ))}
          </select>
        </div>

        <div>
          <label
            htmlFor="contact-subject"
            className="mb-1.5 block text-xs font-medium text-text-secondary"
          >
            Subject
          </label>
          <input
            id="contact-subject"
            type="text"
            maxLength={120}
            value={subject}
            onChange={(e) => setSubject(e.target.value)}
            placeholder="Brief summary of your request or issue"
            className={inputClass}
            required
          />
        </div>

        <div>
          <label
            htmlFor="contact-message"
            className="mb-1.5 block text-xs font-medium text-text-secondary"
          >
            Message
          </label>
          <textarea
            id="contact-message"
            rows={5}
            maxLength={2000}
            value={message}
            onChange={(e) => setMessage(e.target.value)}
            placeholder="Describe your feature request, feedback, or complaint..."
            className={inputClass}
            required
          />
        </div>

        <div>
          <label
            htmlFor="contact-reply-email"
            className="mb-1.5 block text-xs font-medium text-text-secondary"
          >
            Reply Email (optional)
          </label>
          <input
            id="contact-reply-email"
            type="email"
            autoComplete="off"
            maxLength={160}
            value={replyEmail}
            onChange={(e) => setReplyEmail(e.target.value)}
            placeholder="Optional — only if you want a response"
            className={inputClass}
          />
        </div>

        {!SUPPORT_EMAIL && (
          <p className="rounded-control border border-border-subtle bg-surface-secondary px-3 py-2 text-xs text-text-secondary">
            Direct email launch is waiting for a configured support address (
            <code>VITE_SUPPORT_EMAIL</code>). You can still compose and copy your message.
          </p>
        )}

        {errorMessage && (
          <p role="alert" className="text-xs font-medium text-status-anomaly">
            {errorMessage}
          </p>
        )}

        {statusMessage && (
          <p className="text-xs leading-5 text-status-normal">{statusMessage}</p>
        )}

        <div className="flex flex-col gap-2.5 pt-1 sm:flex-row">
          <button
            type="submit"
            disabled={!SUPPORT_EMAIL}
            className="inline-flex flex-1 items-center justify-center gap-2 rounded-control bg-action-primary px-4 py-2.5 text-sm font-semibold text-background transition-opacity hover:opacity-90 disabled:cursor-not-allowed disabled:opacity-45"
          >
            <Mail size={16} aria-hidden="true" />
            Open in Email App
          </button>

          <button
            type="button"
            onClick={handleCopyMessage}
            className="inline-flex items-center justify-center gap-2 rounded-control border border-border-subtle bg-surface-secondary px-4 py-2.5 text-sm font-medium text-text-primary transition-colors hover:bg-surface"
          >
            {copied ? (
              <>
                <Check size={16} className="text-status-normal" aria-hidden="true" />
                Copied
              </>
            ) : (
              <>
                <Copy size={16} aria-hidden="true" />
                Copy Message
              </>
            )}
          </button>
        </div>

        <div className="flex items-center gap-2 pt-1 text-xs text-text-secondary">
          <Wifi size={14} className="shrink-0" aria-hidden="true" />
          <span>
            Internet is only needed when sending your email; all other ExpenseML features stay offline.
          </span>
        </div>
      </form>
    </div>
  );
}
