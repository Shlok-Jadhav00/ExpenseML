import { isTauri } from "@tauri-apps/api/core";

export function isAndroidOfflineRuntime() {
  return (
    isTauri() &&
    typeof navigator !== "undefined" &&
    navigator.userAgent.toLowerCase().includes("android")
  );
}
