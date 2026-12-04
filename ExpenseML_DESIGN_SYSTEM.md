# ExpenseML Frontend Design System

**Status:** Source of truth for all frontend design decisions
**Theme:** Quiet Wealth / Emerald Tech
**Applies to:** Every page, component, chart, form, modal, notification, loading state, and future frontend feature.

## 1. Design philosophy

ExpenseML is a personal-finance and machine-learning product. Its interface should feel **calm, trustworthy, precise, modern, and analytical**—not loud, playful, neon-heavy, or visually crowded.

The existing visual identity is a dark, deep-navy interface supported by emerald green as the primary action color, amber for analytical emphasis, and rose for anomalies and destructive states. Keep the current identity recognizable across every screen.

Design priorities, in order:

1. **Clarity:** users should immediately understand their money, transactions, and model results.
2. **Trust:** use restrained colors, clear labels, consistent numbers, and predictable interactions.
3. **Hierarchy:** primary actions and key financial metrics should stand out without making every element compete for attention.
4. **Consistency:** new screens should look like they belong to the existing ExpenseML application.
5. **Responsiveness:** preserve a usable experience on desktop, tablet, and mobile.

Do not redesign or replace the established visual identity when implementing an unrelated feature.

## 2. Official color palette

Use the existing semantic Tailwind theme tokens defined in `frontend/src/index.css`. These values are the approved palette.

| Semantic token | Hex / value | Intended use |
|---|---|---|
| `background` | `#0B0F17` | Main page/application background |
| `surface` | `#121824` | Cards, sidebar, header, primary panels |
| `surface-secondary` | `#1B2436` | Inputs, nested panels, hover surfaces, subtle fills |
| `action-primary` | `#10B981` | Main buttons, active navigation, primary actions |
| `accent-premium` | `#F59E0B` | Analytical highlights, forecasts, experimental/warning emphasis |
| `text-primary` | `#FFFFFF` | Main headings, important values, primary content |
| `text-secondary` | `#94A3B8` | Supporting text, labels, descriptions, metadata |
| `status-normal` | `#10B981` | Normal / healthy / successful states |
| `status-warning` | `#F59E0B` | Warnings, experimental labels, caution states |
| `status-anomaly` | `#F43F5E` | Anomaly alerts, errors, destructive actions |
| `border-subtle` | `rgb(255 255 255 / 8%)` | Quiet card and control boundaries |
| `focus-ring` | `#10B981` | Keyboard focus outline |

### Color usage rules

- Use `background` for the app canvas; do not make every card the same color as the page.
- Use `surface` for major containers and `surface-secondary` for nested elements and inputs to create depth without gradients.
- Emerald is the primary action color. Use it selectively for the main action, active navigation, focus, and positive/normal status.
- Amber is a secondary semantic accent, especially for forecasts and experimental or warning information. It is not a replacement for the primary action color.
- Rose is reserved for anomaly/error/destructive states. Do not use it as a decorative accent.
- Secondary text should remain visibly readable. Do not reduce opacity so far that labels, helper text, or table metadata become difficult to read.
- Status must never be communicated by color alone. Pair status colors with text and, where appropriate, an icon.
- For charts, use the same palette and its restrained opacity variants. Never introduce a new chart palette without approval.
- Do not add arbitrary hex colors, extra accent colors, gradients, glass/neon effects, or a light theme unless the design-system owner explicitly approves the change and updates this document.

## 3. Typography

The application uses the following fonts, already loaded in `frontend/index.html` and registered in `frontend/src/index.css`:

- **Plus Jakarta Sans:** all normal interface text, headings, navigation, labels, buttons, and explanatory content.
- **JetBrains Mono:** financial amounts, dates/IDs when tabular precision matters, ML scores, and other numeric/technical values.

Typography rules:

- Preserve the existing clean, compact hierarchy. Do not introduce decorative display fonts.
- Page headings are generally modest (around 18–20px) and semibold rather than oversized marketing-style headlines.
- Section/card headings are generally around 14–16px and semibold.
- Body copy is generally around 14px; secondary descriptions and labels are generally 12–13px.
- Financial and ML values should use tabular/monospaced styling where it improves alignment and comparison.
- Use sentence case for headings and controls. Avoid unnecessary all-caps text; reserve uppercase tracking for small metadata labels when already established by the component pattern.

## 4. Shape, borders, and elevation

Use the existing design tokens:

| Token | Value | Use |
|---|---|---|
| `rounded-card` | `14px` | Cards and major panels |
| `rounded-control` | `8px` | Buttons, inputs, selects, compact panels |
| `rounded-badge` | `999px` | Status pills and compact tags |
| `shadow-card` | `0 4px 20px rgb(0 0 0 / 25%)` | Subtle card elevation |

Rules:

- Prefer a subtle border over a heavy shadow. The interface should feel layered, not boxed-in.
- Use `border-border-subtle` for normal dividers and container edges.
- Avoid thick borders, excessive nested cards, strong glow effects, and large drop shadows.
- Keep spacing consistent with the existing Tailwind spacing patterns; the base page padding is 1rem on small screens and 1.5rem from the medium breakpoint upward.

## 5. Existing application layout

Preserve the current application shell in `frontend/src/App.jsx`:

- Fixed left sidebar on desktop, approximately 240px wide.
- Top bar approximately 64px tall, using the surface color with a subtle translucent/backdrop treatment.
- Main content uses a flexible width and existing responsive padding.
- On small screens, the sidebar becomes a dismissible drawer with an overlay.
- Keep page content aligned and avoid horizontal overflow.

When adding a page or section, follow existing patterns from `Dashboard.jsx`, `TransactionHistory.jsx`, `AddTransaction.jsx`, `MLInsights.jsx`, and `Account.jsx`. Reuse shared layout and UI components where practical.

## 6. Component styling rules

### Buttons

- Primary action: emerald fill, dark foreground, rounded-control shape, clear semibold label.
- Secondary action: quiet surface/border treatment with primary text.
- Destructive action: rose styling and an explicit confirmation step for irreversible operations.
- Disabled state must be visibly disabled and must not resemble an active action.
- Use restrained hover/focus/pressed transitions; avoid large motion or attention-grabbing animation.

### Cards and panels

- Standard card: `bg-surface`, subtle border, `rounded-card`, modest padding, optional `shadow-card`.
- Nested information: `bg-surface-secondary` with a subtle border and `rounded-control`.
- Do not wrap every line or small item in its own card. Use whitespace and dividers to maintain hierarchy.

### Inputs and forms

- Use `bg-surface-secondary`, subtle border, primary text, secondary placeholder, `rounded-control`, and the emerald focus ring.
- Labels must remain visible; do not rely on placeholders as labels.
- Validation errors use the anomaly/error semantic color and include explanatory text.
- Keep form widths readable and controls comfortable to use on touch screens.

### Navigation

- Active navigation uses a low-opacity emerald background and emerald text/icon.
- Inactive navigation uses secondary text and a subtle surface hover.
- Preserve icon size/stroke consistency with the existing Lucide icon usage.

### Status badges

Use the existing `AnomalyBadge` semantic behavior:

- Normal: emerald + label/icon.
- Anomaly: rose + label/icon.
- Warning/experimental: amber + label/icon.
- Not applicable/neutral: secondary surface + secondary text.
- Error: rose + label/icon.

Do not invent new meanings for these colors.

### Charts and financial data

- Keep chart backgrounds integrated into the surface; avoid decorative chart containers that overpower the data.
- Use readable axis labels and subtle gridlines based on secondary text/border tokens.
- Maintain consistent currency formatting and aligned numeric values.
- Highlight only the most important series or data point. Avoid assigning a different bright color to every category without a clear meaning.
- Always provide a clear empty/loading/error state when chart data is unavailable.

## 7. Interaction and state design

- Loading: use the existing skeleton treatment (`animate-skeleton`) or `LoadingSpinner`; do not leave blank areas without feedback.
- Empty: explain what is missing and offer one relevant next action where appropriate.
- Error: use the existing `ErrorBanner`/error treatment; give a useful, safe message and retry action when appropriate.
- Success: use restrained emerald feedback; do not show intrusive celebratory effects for routine actions.
- Experimental ML features must retain a visible amber “Experimental” indication where appropriate. Do not imply experimental forecasts are guaranteed.
- Use consistent hover, focus, disabled, and pressed states.
- Respect `prefers-reduced-motion`; do not add animations that override the existing reduced-motion support.

## 8. Accessibility and responsive behavior

- Preserve keyboard navigation and the global visible focus ring.
- Do not use color as the only carrier of status or meaning.
- Maintain readable contrast for primary and secondary text against all surfaces.
- Give icon-only buttons accessible labels.
- Use semantic HTML, associated form labels, and clear validation messaging.
- Test new layouts at narrow mobile width, tablet width, and desktop width.
- Prevent clipped labels, horizontal scrolling, overlapping controls, and tiny touch targets.

## 9. Mandatory rules for AI coding agents

Before making **any** frontend change:

1. Read this `DESIGN_SYSTEM.md` in full.
2. Inspect `frontend/src/index.css` and the closest existing page/component before editing.
3. Reuse the established semantic color tokens and existing components instead of inventing new styles.
4. Match the current ExpenseML dark Emerald Tech visual identity. A new feature is not permission to redesign the entire website.
5. Do not change the palette, fonts, global radii, shadows, navigation shell, or overall visual language unless the user explicitly requests a redesign.
6. Do not add a second styling framework, theme library, or unrelated UI dependency for a routine frontend task.
7. Keep changes scoped to the requested feature; do not restyle unrelated pages.
8. Verify the frontend production build and inspect the changed screen at desktop and mobile sizes.
9. Report any intentional design-system deviation and why it was necessary. If a new color/token is truly needed, propose it first and update this document only with explicit approval.

**Priority rule:** When an agent's default design preference conflicts with this document, this document and the existing ExpenseML UI take precedence unless the user explicitly approves a redesign.
