import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrandHeader } from "./features/brand/BrandHeader";
import { ScanPage } from "./features/scan/ScanPage";
import "./styles/index.css";

const root = document.getElementById("root");
if (!root) throw new Error("Missing Nightjar root");

createRoot(root).render(
	<StrictMode>
		<a className="skip-link" href="#main">
			Skip to main content
		</a>
		<BrandHeader />
		<ScanPage />
	</StrictMode>,
);
