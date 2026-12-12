import "./i18n"; // initialize i18next (bundled en/es) before first render
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";

// Desktop app: never show the WebView2/browser default context menu
// (Back/Refresh/Save as/Print/Inspect…); the app has no custom menu yet.
document.addEventListener("contextmenu", (e) => e.preventDefault());

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
