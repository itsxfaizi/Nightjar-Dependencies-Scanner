import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrandHeader } from "./features/brand/BrandHeader";
import "./styles/index.css";

const root = document.getElementById("root");
if (!root) throw new Error("Missing Nightjar root");

createRoot(root).render(
  <StrictMode>
    <a className="skip-link" href="#main">Skip to main content</a>
    <BrandHeader />
    <main id="main" className="wrap" tabIndex={-1}>
      <h1 className="m-0">Nightjar frontend preview</h1>
      <p>The scanner remains available in the original Rust-served interface.</p>
    </main>
  </StrictMode>,
);
