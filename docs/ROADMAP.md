# OmniBar — Todo lo que podemos hacer

> Inventario de funcionalidades, configuración, apariencia y distribución de UI
> relevadas de [KimiCodeBar-Windows](https://github.com/JYH1878/KimiCodeBar-Windows)
> y [CodexBar](https://github.com/steipete/CodexBar), cruzadas contra el estado
> actual de OmniBar (2026-12-12). Nada de esto está implementado todavía salvo
> que se indique lo contrario: es la lista para decidir qué entra y en qué orden.

**Decisión registrada:** como primera feature se eligió **Alertas completas**
(pausada a pedido del autor hasta revisar este documento).

> **Estado (2026-12-12):** §1 implementada (motor puro en `core`, persistencia
> en `service`, canales Windows + overlay + UI en `gpui`); ver
> `odd/tasks/alerts.md` y el CHANGELOG. El toast WinRT es best-effort: en
> builds unpackaged sin acceso directo en el menú Inicio puede no mostrarse,
> y el overlay en pantalla cubre ese caso. Pace predictivo y umbral de saldos
> quedaron fuera por decisión del autor.

## Cómo leerlo

- **Estado:** ✅ ya está · 🟡 parcial · ➕ no está · ⚠️ decisión de producto previa
- **Fuente:** `[Kimi]` KimiCodeBar-Windows · `[CodexBar]` CodexBar · `[Ambos]`
- **Esfuerzo:** S (chico) · M (mediano) · L (grande)

---

## 1. Alertas y notificaciones `[Ambos]` — primera elegida ✅ implementada (2026-12-12)

- [x] ✅ **Icono del tray en rojo** cuando un proveedor baja del umbral `[Kimi]` (S)
- [x] ✅ **Notificación del sistema (toast de Windows)** al bajar del umbral `[Kimi]` (M) — best-effort en unpackaged, ver nota arriba
- [x] ✅ **Umbral por ventana** (sesión/semanal) y **por proveedor** (Global/Custom/Off) `[CodexBar]` (M)
- [x] ✅ **Aviso de reset próximo**: ventana 5h a <15 min de resetear `[Kimi]`; próximos resets en general `[CodexBar]` (S) — tick de 60 s independiente del intervalo de refresco
- [x] ✅ Eventos de sesión agotada / restaurada `[CodexBar]` (M)
- [x] ✅ Aviso de **credencial por vencer** (token OAuth próximo a expirar) `[CodexBar]` (S) — ventana de 7 días, una vez por expiración; requiere `expires_at_unix` estampado al guardar (las claves pegadas no tienen vencimiento)
- [x] ✅ Toggle de sonido y de alerta en pantalla (overlay) `[CodexBar]` (M)
- [ ] ➕ Umbral propio para saldos en dinero (ej. DeepSeek en CNY si se suma ese proveedor) `[Kimi]` (S) — fuera de §1 por decisión del autor (sin DeepSeek todavía)
- [x] ✅ El ajuste `alert_threshold_percent` (default 20%) ahora **sí dispara**: motor edge-triggered en `core` (sin re-disparos por el mismo estado; snapshots stale o no-Ok nunca alertan)
- [x] ✅ Alertas predictivas de pace `[CodexBar]` (S) — evento `PaceRunningOut` una vez por ciclo de reset cuando la proyección se agota antes; canales toast/overlay (sin sonido), cableado vía el motor de alertas de §1

## 2. Actualizaciones y distribución `[Ambos]`

- [ ] ➕ **Auto-update silencioso** desde GitHub Releases: chequeo al abrir, badge en el panel → página de release `[Kimi]` (M)
- [ ] ➕ Canales stable/beta y toggles "chequear automáticamente" / "descargar e instalar automáticamente" `[CodexBar]` (M)
- [ ] ➕ Botón "Check for updates" en Ajustes (footer) `[Ambos]` (S)
- [ ] ➕ **Firma de binarios** (SignPath u otro): hoy los builds son unsigned y Smart App Control de Windows puede bloquearlos (ya documentado en releases.md) (M)
- [ ] ➕ Publicar también **zip portable**, **Scoop** y **winget** además del NSIS `[Kimi]` (M)
- [ ] ✅ El workflow `release.yml` ya publica el GitHub Release con notas autogeneradas (nunca corrido en remoto: falta pushear el repo, ver §10)

## 3. Atajos de teclado y CLI `[Ambos]`

- [x] ✅ **Hotkey global grabable** (ej. `Ctrl+Shift+K`, off por defecto) para mostrar/ocultar el panel `[Kimi]` (M) — grabador en Ajustes; hilo de registro propio con relectura de settings
- [x] ✅ Atajos locales tipo `Ctrl+1..9` para ir a la página del proveedor, `Ctrl+R` refrescar `[CodexBar]` (S) — en el panel con foco
- [x] ✅ **CLI `--status`**: `omnibar.exe --status` imprime JSON de snapshots, exit codes 0/1/2 `[Kimi]` (M) — 0 todos los configurados Ok, 1 alguno no-Ok, 2 ninguno configurado
- [x] ✅ "Cycle provider" (rotar proveedor visible) como segundo atajo global `[CodexBar]` (S) — segundo hotkey grabable, off por defecto

## 4. Cuentas y proveedores

- [x] ✅ **Multi-cuenta por proveedor**: hasta 10 cuentas, renombrar/borrar (con confirmación), badges de método (Key/OAuth) `[Kimi]` (L) — registro en `settings.json`, secretos por cuenta en el vault (partidos si son grandes); reordenar por drag diferido (el orden es el del registro/etiqueta)
  - Hoy: exactamente 1 credencial por proveedor (`provider:default` en el vault). Requiere migración sin perder secretos guardados.
- [ ] ➕ Claves API extra por cuenta (hasta 5) solo para atribuir uso local — solo tiene sentido si se aprueba el escaneo de logs (§7) `[Kimi]` (M)
- [ ] ➕ **DeepSeek** (saldo CNY total/recargado) y **GLM Coding Plan** (5h/semanal, planes por créditos) como proveedores nuevos `[Kimi]` (M c/u)
- [ ] ➕ Evaluar proveedores extra de CodexBar (116 registrados; los viables sin CLIs locales serían APIs de saldo/cuota oficiales, uno por uno) `[CodexBar]` (M c/u)
- [ ] ➕ **Estado de proveedores** (polling de incidentes, puntito en UI) `[CodexBar]` (M)
- [ ] ➕ Selección de **fuente por proveedor** (auto/web/cli/oauth/api) — `cli` y `web` chocan con la decisión S3 (ver §11); `oauth/api` ya es el camino actual `[CodexBar]` (M)
- [ ] ➕ **Color de acento por proveedor** (hex + picker, reset a default de marca) `[CodexBar]` (S)

## 5. Refresco (polling)

- [x] ✅ **Modo adaptativo**: 1 min si hubo actividad reciente (aperturas/tray actions en los últimos 10 min) / intervalo configurado si está idle `[Ambos]` (M) — toggle en Ajustes, apagado por defecto
- [x] ✅ Frecuencias discretas Manual/1/2/5/15/30 min + "refrescar al abrir el panel" `[CodexBar]` (S) — Manual = sin auto-refresco periódico; el refresco al abrir es un toggle (on por defecto). Valores legacy fuera de la escala se ajustan al discreto más cercano (1440 → 30)
- [x] ✅ **Low-power mode**: tope de auto-refresco a 30 min `[CodexBar]` (S) — toggle, apagado por defecto; Manual sigue siendo Manual
- [x] ✅ El intervalo libre 1–1440 quedó reemplazado por la escala discreta de arriba; el scheduler es por vencimiento (poll de 15 s), así los cambios de cadencia aplican en vivo

## 6. Panel, widget y distribución de UI

- [x] ✅ **Modo minimal** `[Kimi]`: detalle muestra solo ventanas sesión/semanal; oculta mensual/tendencia/daily/export/membresía (S) — toggle en Ajustes
- [ ] ➕ Vista **Quota/Tokens** segmentada en el Overview `[Kimi]` — la parte Tokens requiere la decisión de logs locales (⚠️ §11)
- [x] ✅ Página terminal **"+"** en el pager que abre Ajustes → agregar cuenta (deep-link que expande y enfoca el formulario) `[Kimi]` (S) — dot terminal tras las cuentas (fuera del ciclo de teclado); crea Ajustes con el picker expandido o lo activa y expande in-place; elegir proveedor enfoca el input de secreto
- [x] ✅ Pager con **drag + momentum** (antes: rueda y dots) `[Kimi]` (S) — swipe horizontal en todo el panel: la velocidad al soltar se proyecta 180 ms (distancia proyectada ≥48px pagina; flick ≥0.35px/ms con ≥12px también); una página por gesto, destino anclado a la página de inicio del gesto para no componerse con el click de la card; preview en vivo durante el arrastre (la página actual se desliza y la vecina entra por el lado; salir de la ventana finaliza el gesto)
- [ ] ➕ Mascota animada en el panel (Kimi tiene un dumpling que mira/parpadea) — cosmético, opcional `[Kimi]` (M)
- [ ] ➕ **Widget tipo Orb** (anillo con % de la ventana más ajustada) además de la barrita actual `[Kimi]` (M)
- [ ] ➕ Widget: **opacidad** 30–100%, **ocultar en fullscreen**, **dock a bordes** al arrastrar, hover expande (350ms) / colapsa (180ms), métrica central elegible (ventana más ajustada / 5h / 7d) y cuenta fijada `[Kimi]` (M)
- [x] ✅ Formato de reset elegible: **countdown vs hora de reloj** `[CodexBar]` (S) — las cards ahora muestran la renovación por ventana (antes no se mostraba); reloj = hora local HH:MM
- [x] ✅ Barras "como restante / como usado", marcadores de umbral sobre las barras, toggles de mostrar créditos/saldos/gastos `[CodexBar]` (S) — el modo usado también cambia el % numérico; marcador en el umbral efectivo por ventana
- [x] ✅ Layout del Overview **Detailed/Compact** y máximo de proveedores visibles (hasta 6) `[CodexBar]` (S) — el máximo acota las cards del overview; las páginas de detalle no cambian
- [x] ✅ Layout multi-cuenta Segmented/Stacked — depende de §4 `[CodexBar]` (M) — setting `multi_account_layout` en Ajustes → General: Segmented = una card por cuenta (default), Stacked = una card por proveedor con un bloque por cuenta adentro (chip + barras; click abre el detalle de esa cuenta)

## 7. Historial, analytics y pace

- [x] ✅ **Pace/burndown** `[CodexBar]`: ritmo de consumo con signo ("en déficit/en reserva"), "se agota en…" / "dura hasta el reset", modelo de días laborables y objetivo diario para cuotas mensuales (M) — motor puro en core desde el historial propio; panel de pace en el detalle del proveedor
  - Se puede calcular desde **nuestro propio historial** (ya guardamos muestras): no requiere logs locales.
- [ ] ⚠️ **Stats locales de tokens** `[Kimi]`: hoy/ayer, 7 días, por modelo, tasa de salida 10 min, cache-hit — leyendo `sessions/**/wire.jsonl` y logs de Claude Code/Codex/OpenCode
- [ ] ⚠️ **Dashboard Usage & Spend** `[CodexBar]`: rangos 7/30/90d/365d, gasto por modelo/proyecto/sesión, heatmap anual — escanea SQLite WAL de sesiones (25k sesiones / 256 MiB)
  - ⚠️ Ambas chocan con la decisión S3 del proyecto ("sin CLIs instalados, sin escanear logs"): solo entran si esa decisión se revisa explícitamente.
- [ ] ➕ Heatmap / ledger diario más largo (hoy retenemos 30 días) `[CodexBar]` (M)
- [ ] 🟡 Ya existe: tendencia 24h dual con inspección por hover/flechas, huecos >30 min cortados, barras de delta 7 días, descarga de historial (CSV). "Exportar" JSON además de CSV sería un extra chico `[Kimi]` (S)

## 8. Apariencia

- ✅ **47 temas** (Gentle Shell + populares) con preview cards, fondos animados por escenas y picker de fuentes UI/mono con fuentes del sistema — **OmniBar ya supera a ambos repos** (Kimi: system/dark/light; CodexBar: sigue al sistema)
- [ ] ➕ **Fondo de panel con imagen propia** (PNG/JPG/WebP ≤10MB) además de las escenas — único ítem de apariencia donde Kimi suma algo `[Kimi]` (M)
- [ ] ➕ Presets de fondo de panel estilo Kimi (night/aurora/violet/ember/glass) como alternativa a las escenas `[Kimi]` (S)
- [ ] ➕ **Densidad / escala de fuente** (chico/regular/grande) y toggle de dígitos mono `[CodexBar]` (M)
- [ ] ➕ Icono del tray monocromo vs a color (con la variante de alerta de §1) `[CodexBar]` (S)
- [ ] ➕ Color de barras por proveedor (tint) en la barrita `[CodexBar]` (S)

## 9. Ajustes: estructura y extras de configuración

- [ ] ➕ Paneles nuevos en Ajustes según features que entren: **Notificaciones**, **Avanzado** (servidor HTTP local, ocultar info personal, deshabilitar keychain), **About** (versión + updates) `[CodexBar]` (M)
- [x] ✅ **Diagnósticos**: exportar logs redactados, abrir carpeta de logs `[Kimi]` (S) — exporta omnibar-diagnostics.txt en la carpeta de configuración
- [x] ✅ **Preferencias portables**: exportar/importar ajustes JSON `[CodexBar]` (S) — exporta omnibar-settings-export.json; importar lee omnibar-settings-import.json de la misma carpeta y reemplaza todo (normalizado)
- [ ] ➕ Buscador y ordenamiento de la lista de proveedores en Ajustes (alfabético / por reset semanal, filtro "solo habilitados", deshacer orden) `[CodexBar]` (M)
- [ ] ➕ Reordenar proveedores con drag en Ajustes (el orden alfabético en panel se mantiene) `[CodexBar]` (S)
- [ ] 🟡 Hoy: sidebar Proveedores/Apariencia/General estilo Gentle Shell (Kimi usa tarjetas colapsables en 1 columna; CodexBar, sidebar con panes — nuestro modelo ya está del lado CodexBar)
- [x] ✅ Detección de idioma del sistema al primer arranque (S) — solo cuando no existe settings.json; es si el idioma UI del SO es español

## 10. Repo open source (ya configurado, pendiente de validación)

- ✅ Plantillas de issues/PR, `CODE_OF_CONDUCT`, `CONTRIBUTORS`, `CHANGELOG`, `AI_POLICY`, `TRADEMARKS`, `docs/` (quickstart/architecture/providers/releases), `AGENTS.md`, renovate, `.gitattributes`; CI ahora corre i18n/themes checks y `release.yml` publica el Release de verdad
- [ ] ➕ **Crear el remote en GitHub y pushear** (nada se publicó todavía: CI y release nunca corrieron en remoto) (S)
- [ ] ➕ Validar la primera corrida de CI en Windows y un tag de release completo
- [ ] ➕ Completar el link de contacto en `.github/ISSUE_TEMPLATE/config.yml` cuando exista la URL pública (hoy está vacío a propósito: no inventar URLs)
- [ ] ➕ Firma de binarios (§2) para que Smart App Control no bloquee a usuarios nuevos

## 11. Decisiones de producto a tomar antes de implementar

1. **Logs locales (S3)**: ¿se mantiene "sin escanear CLIs ni logs de sesión"? Bloquea stats de tokens, dashboard Usage & Spend y claves extra de atribución. Pace (§7) NO depende de esto.
2. **Multi-cuenta**: ¿vale el refactor del vault (hoy 1 credencial/proveedor) y la migración de secretos existentes? — **Resuelto (2026-12-12): sí, implementado**; la credencial legacy `default` migra transparente como cuenta principal.
3. **Auto-update**: ¿actualizador propio con feed de GitHub + llave pública, o chequeo manual con badge (estilo Kimi) sin descargar solo?
4. **Alcance de proveedores**: ¿se suman DeepSeek/GLM (planes con cuota oficial por API) o se sigue con los 4 actuales?
5. **Plugins/hooks de CodexBar** (JS de usuario, ejecutables por evento): ¿entran alguna vez o quedan fuera de alcance v1? Recomendación: fuera por ahora.

## 12. Orden sugerido (propuesta, a confirmar)

| Fase | Contenido |
|---|---|
| 0 | Pushear repo, validar CI + primer release (§10) |
| 1 | **Alertas completas** (§1) — elegida como primera |
| 2 | Refresco adaptativo + display §6 parcial (§5 ✅, §6 ✅/pendiente mixto) |
| 3 | Hotkey global + CLI `--status` + diagnósticos (§3, §9) ✅ |
| 4 | Auto-update + distribución (winget/Scoop/portable) + firma (§2) |
| 5 | Multi-cuenta (§4 ✅) + proveedores nuevos si se aprueban (§4) |
| 6 | Pace/burndown desde historial propio (§7) ✅ |
| 7 | Widget orb/opacidad/fullscreen + fondo con imagen propia + densidad (§6, §8) |
| 8 | Solo si se revisa S3: stats locales y Usage & Spend (§7) |
