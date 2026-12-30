# NetLab Workstation — Lista de Mejoras UI/UX

> Leyenda de estado para el agente:
> - `[ ]` por hacer
> - `[ - ]` haciendo
> - `[ x ]` hecho

## 1. Estilo Visual (Flat Design — Office 2013 Dark)
- [x] Eliminar esquinas redondeadas tipo "cápsula" (`Rounding::ZERO` o `2.0` máximo en `widgets` y `window_rounding`).
- [x] Aplicar jerarquía tonal plana por zonas (sin cajas anidadas innecesarias):
  - [x] Barra de Menús + Pestañas del Ribbon: tono base oscuro (`#0f141d`).
  - [x] Cuerpo del Ribbon: tono ligeramente más claro (`#192130`).
  - [x] Paneles laterales y Cajón inferior: tono intermedio (`#121824`) con divisores planos de `1px`.
  - [x] Lienzo central: tono más profundo (`#090d14`).
  - [x] Barra de estado global inferior: color sólido de acento (azul `#0e5a8a` / `#1d4ed8` con texto blanco).
- [x] Estilizar la Barra de Menús (`Archivo`, `Edición`, `Ver`, `Laboratorio`, `Herramientas`, `Ayuda`) como una franja plana continua (sin aspecto de botones sueltos con borde).
- [x] Quitar `· nativo egui` de la barra de estado inferior (dejar solo `v0.1.0`).

## 2. Arquitectura, Cabecera y Paneles
- [ ] Corregir el orden vertical en la cabecera: `Barra de Menús` → `Ribbon` → `Pestañas de Documento` (`Inicio`, `Topología`, `Máquinas`, `Red`, `Recursos`).
- [ ] Cambiar automáticamente la pestaña del Ribbon a `Topología` al abrir un laboratorio desde `Inicio`.
- [ ] Alinear la etiqueta de cada grupo del Ribbon (`Dispositivos y enlaces`, etc.) centrada *exclusivamente* debajo de su propio bloque de botones, separada por `ui.separator()`.
- [ ] Diferenciar el contenido de las pestañas del Ribbon: `Topología` (creación de nodos, cableado, cámara) vs `Simulación` (iniciar/detener todo, snapshots, validar).
- [ ] Arreglar el redimensionamiento del Cajón Inferior (`Terminal`): usar `Id` estable, `.resizable(true)`, `.default_height(180.0)` y `.min_height(90.0)` sin sobrescribir la altura en cada frame para que no vuelva al mínimo.
- [ ] Hacer movibles todos los cuadros de diálogo (`egui::Window::new(...)` con `.movable(true)` y `.collapsible(false)`), incluido `Nuevo laboratorio`.
- [ ] Añadir botón `← Resumen del lab` / `✕ Deseleccionar` en la cabecera del `Inspector` cuando haya un nodo seleccionado (y permitir deseleccionar haciendo clic en el lienzo vacío o en el ítem activo del panel izquierdo).

## 3. Vistas (`Inicio`, `Recursos`, `Ajustes`, `Máquinas`, `Red`)
- [x] **`Inicio` (`Salud del entorno`):** unificar las 13 comprobaciones en filas de ancho uniforme dentro de un contenedor limpio o grilla de 2 columnas con badge visual (`OK` en verde / `WARN` en ámbar) y centrar el layout principal.
- [x] **`Recursos` vs `Ajustes` (separar vistas actualmente idénticas):**
  - [x] Dejar en `Recursos` **únicamente** archivos e imágenes (`Directorio de ISOs`, `Subir ISO`, imágenes `qcow2` y archivos del lab).
  - [x] Dejar en `Ajustes` **únicamente** configuración (`Preflight del entorno`, ruta del workspace, URL del daemon, opciones por defecto de QEMU/red).
  - [x] Mover `Exportar / importar laboratorio` al menú `Archivo` / `Inicio`, y `Zona peligrosa (Eliminar laboratorio)` a `Inicio`.
- [x] **`Máquinas`:** aprovechar el ancho disponible (grilla de 2 columnas o tarjetas más anchas con rutas truncadas + tooltip), destacar `▶ Iniciar` y separar `Eliminar...` hacia la derecha.
- [x] **`Red`:** aumentar el tamaño de fuente de la columna `MAC` y deshabilitar/ocultar `Master L2` en la interfaz `lo` (loopback).

## 4. Iconografía, Glifos y Lienzo de Topología
- [x] Integrar `egui-phosphor` en `FontDefinitions` (o iconos vectoriales propios) para eliminar todos los glifos rotos `▯` en `Inicio`, barra de estado, `Red` (`Bridges`) y `Enlaces` (`↔`).
- [x] Añadir un icono identificativo a cada tipo de equipo en el lienzo y en el Explorador izquierdo (`Equipo/VM` = PC, `Switch/Bridge` = Switch, `Router` = Router, `Internet` = Globo/Nube).
- [x] Colocar el puerto de las VMs (`Equipo`) en el borde superior (o borde orientado hacia su nodo conectado) para que los cables con `CubicBezierShape` no crucen por detrás de la tarjeta.
- [x] Verificar que el clic en un nodo del lienzo lo seleccione visualmente y actualice el `Inspector` derecho.

## 5. Verificación
- [x] Ejecutar `cargo check` y `cargo clippy` sin errores ni warnings.
- [x] Ejecutar `cargo test` sin regresiones.
