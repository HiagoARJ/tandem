import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./fonts.css";
import "./styles.css";
// Importado antes do App: o motor de temas instala os ouvintes (tema do Windows, movimento
// reduzido, reflexo que segue o cursor) e já aplica os atributos no `<html>`.
import "./stores/theme";
import App from "./App";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
