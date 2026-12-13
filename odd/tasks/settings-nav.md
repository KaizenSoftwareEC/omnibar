# OmniBar — Settings sidebar por categorías y subcategorías

Branch: `feature/omnibar-v1` · Delivery: ask-on-risk (default) · Test runners: `cargo test -p core -p service`, `cargo test -p gpui` (Docker WSL), `node scripts/check-locales.mjs`, `cargo xwin check --manifest-path crates/gpui/Cargo.toml --all-targets` (Docker `omnibar-xwin`).
Source inventory: user request with sidebar screenshot (categories with expandable subcategories, selected subcategory highlighted).

## Specs

- S1: "Separame por categorias y subcategorias asi la sidebar no por tabs" — la sidebar de Ajustes deja de ser tabs sueltas (Proveedores/Apariencia/General) y pasa a árbol categoría → subcategorías expandible estilo captura: fila de categoría con ícono y chevron, subcategorías indentadas al expandir, subcategoría activa resaltada.
- S2 (existing invariants kept): mismo contenido de ajustes, mismos valores/persistencia; el deep-link "+" del pager sigue aterrizando en Proveedores con el picker expandido; la búsqueda de la sidebar sigue filtrando.

Assumptions (marked): Proveedores tiene una sola subcategoría («Cuentas»); Apariencia se parte en Temas / Tipografía / Panel (el grupo de visualización del panel sale del pane General a Apariencia); General se parte en Arranque (idioma + superficies), Refresco, Alertas, Teclado y Datos, reutilizando los grupos que ya existen en el pane. Una sola categoría expandida a la vez (acordeón); click en una categoría la expande y salta a su primera subcategoría.

## Tasks

- T1 (S1) Modelo de navegación: `Category`/`Page` reemplazan a `Section` + `appearance_fonts_tab`; sidebar acordeón con chevrons, indentación y resaltado; búsqueda filtra categorías/subcategorías (categoría expandida si hay match). Route: inline. Status: pending.
- T2 (S1) General partido en subpáginas por sus grupos existentes (arranque+idioma, refresco, alertas, panel, teclado, datos) sin cambiar controles ni patches. Route: inline. Status: pending.
- T3 (S1) Apariencia sin tabs internos: Temas y Tipografía como subpáginas (mismo pane parametrizado), Panel como subcategoría nueva bajo Apariencia. Route: inline. Status: pending.
- T4 (S1) Verificación completa + certificación en vivo en Windows (sidebar árbol, deep-link "+" sigue aterrizando en Proveedores → Cuentas). Route: inline. Status: pending.

## Log

- L1 (user, verbatim): "Separame por categorias y subcategorias asi la sidebar no por tabs" (con captura de sidebar tipo VS Code: CATEGORÍAS, buscador, General >, Apariencia ⌄ con subcategorías, Teclado >, Agentes >, Modelos >, Dispositivos >, Integraciones >).
- Next step: T1–T3 implementación y T4 verificación con certificación en vivo.
