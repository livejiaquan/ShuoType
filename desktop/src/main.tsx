import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import ErrorBoundary from "./components/ErrorBoundary";
import Recovery from "./pages/Recovery";

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ErrorBoundary>
      {window.location.hash === "#recovery" ? <Recovery /> : <App />}
    </ErrorBoundary>
  </React.StrictMode>,
);
