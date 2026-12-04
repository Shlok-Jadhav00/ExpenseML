import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { isTauri } from "@tauri-apps/api/core";
import { isAndroidOfflineRuntime } from "./lib/runtime";
import "./index.css";

async function startApplication() {
  const rootElement = document.getElementById("root");
  if (!rootElement) {
    throw new Error("Application root element was not found");
  }

  const root = createRoot(rootElement);
  if (isTauri()) {
    const { default: NativeApplication } = isAndroidOfflineRuntime()
      ? await import("./pages/OfflineApp.jsx")
      : await import("./pages/OfflinePrototype.jsx");
    root.render(
      <StrictMode>
        <NativeApplication />
      </StrictMode>
    );
    return;
  }

  const [{ BrowserRouter }, { AuthProvider }, { default: App }] = await Promise.all([
    import("react-router-dom"),
    import("./lib/AuthContext"),
    import("./App.jsx"),
  ]);
  root.render(
    <StrictMode>
      <BrowserRouter>
        <AuthProvider>
          <App />
        </AuthProvider>
      </BrowserRouter>
    </StrictMode>
  );
}

void startApplication();
