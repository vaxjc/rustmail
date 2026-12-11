import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import { App } from "./App";
import { migrateLegacyStorage } from "./lib/legacyStorage";
import { localeReady } from "./lib/i18n";
import "./styles.css";

migrateLegacyStorage();

// A language that isn't built in (German, French…) is downloaded first, so the app doesn't flash English.
void localeReady.finally(() =>
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <BrowserRouter>
        <App />
      </BrowserRouter>
    </StrictMode>,
  ),
);
