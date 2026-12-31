# 📖 Guía de Usuario de Fichio

> Guía completa para usar **Fichio Care** y **Fichio Vet** — historia clínica
> digital *offline-first*. Sirve para ambas apps: donde diga "Fichio" aplica
> a los dos perfiles; las diferencias están en
> [§13 Diferencias de Fichio Vet](#13-diferencias-de-fichio-vet).
>
> Los nombres de botones y pantallas están tomados tal cual de la app — si
> algo no coincide, es un bug, reportalo (ver [§12](#12-reportar-problemas)).

**Contenido**

1. [Qué es Fichio y qué no es](#1-qué-es-fichio-y-qué-no-es)
2. [Instalación](#2-instalación)
3. [Primer inicio: administrador y frase semilla](#3-primer-inicio-administrador-y-frase-semilla)
4. [Conocé la pantalla principal](#4-conocé-la-pantalla-principal)
5. [Tu perfil profesional](#5-tu-perfil-profesional)
6. [Pacientes: alta y búsqueda](#6-pacientes-alta-y-búsqueda)
7. [Entries: el registro clínico](#7-entries-el-registro-clínico)
8. [Historia Clínica: la ficha del paciente](#8-historia-clínica-la-ficha-del-paciente)
9. [Exportar la historia clínica](#9-exportar-la-historia-clínica)
10. [Administración](#10-administración)
11. [Acceso y recuperación](#11-acceso-y-recuperación)
12. [Reportar problemas](#12-reportar-problemas)
13. [Diferencias de Fichio Vet](#13-diferencias-de-fichio-vet)
14. [Buenas prácticas de seguridad](#14-buenas-prácticas-de-seguridad)
15. [Glosario](#15-glosario)

---

## 1. Qué es Fichio y qué no es

**Fichio es**: una historia clínica que corre **en tu computadora, sin internet
ni cuentas en la nube**. Los datos clínicos (fichas, entries) se guardan
**cifrados** y cada entry clínica queda **firmada digitalmente**. Nadie — ni
Fichio, ni tu proveedor de internet — puede leerlos; solo quienes tienen la
contraseña de la instalación.

**Fichio no es** (todavía, en esta beta):

- ❌ **No sincroniza entre equipos**: cada computadora es un mundo. El
  **respaldo** es tu única copia.
- ❌ **No tiene auto-actualización**: las versiones nuevas se descargan e
  instalan encima (los datos quedan — [§14](#14-buenas-prácticas-de-seguridad)).
- ❌ **La historia clínica no se exporta a PDF** (sí a Markdown firmado — [§9](#9-exportar-la-historia-clínica)). Las **solicitudes de estudios** sí se pueden imprimir o guardar como PDF desde su vista previa (pestaña **Solicitudes**).
- ❌ **No es un sistema de turnos ni facturación**: es historia clínica.
- ⚠️ **Las entries no se editan ni se borran** — son inmutables y firmadas
  (integridad clínica). Para corregir un error, creás una entry nueva; la
  anterior queda como constancia.

<!-- CAPTURA: 01-app-hero — Pantalla de login con el título de la app -->

---

## 2. Instalación

### Windows (10 / 11, 64-bit)

1. Descargá el instalador desde la
   [página de la release](https://github.com/enrique-carbo/historia-clinica-tauri/releases)
   (`Fichio.Care_0.5.0_x64-setup.exe` o `Fichio.Vet_0.5.0_x64-setup.exe`).
2. Doble clic → **Instalar**.
3. ⚠️ **Windows va a advertir** ("Windows protegió tu computadora" o "App no
   reconocida"): el binario aún no tiene certificado comercial de firma.
   Es esperado en la beta — hacé clic en **Más información → Ejecutar de
   todas formas**.
4. Si falta WebView2, el instalador lo descarga solo (única vez que
   necesitás internet).

También podés instalar Care y Vet en la misma PC: son coinstalables.

### Linux (amd64)

| Querés | Usá |
|---|---|
| Debian / Ubuntu | archivo `.deb` |
| Cualquier distro | archivo `.AppImage` |

- **.deb**: doble clic en el gestor de paquetes, o
  `sudo apt install ./Fichio.Care_0.5.0_amd64.deb`
- **AppImage**: `chmod +x *.AppImage` y doble clic (no requiere instalación).
- Si queja de dependencias en Debian/Ubuntu:
  `sudo apt install libwebkit2gtk-4.1-0`

**Requisitos**: ~130 MB de disco (incluye el modelo de dictado); sin internet
(salvo instalar/actualizar). Los instaladores Linux de 0.5.0 se compilan en
Ubuntu 24.04 (glibc 2.39): corren en Debian 13 / Ubuntu 24.04 / LMDE 7 o
superiores.

### Android (tablet, APK debug de prueba)

Hay además un **APK Android debug de Fichio Care** (arm64, standalone) para
probar en tablets. **No forma parte de la release pública todavía** y el
frente está congelado; se obtiene del artifact `android-debug` del workflow
*Release* en GitHub Actions o de quien te lo pase.

- **Instalación (sideload)**: habilitá “Instalar apps desconocidas” para el
  explorador de archivos y abrí el `.apk`. Actualizaciones manuales: instalá
  el APK nuevo encima (los datos quedan).
- **Sin sync**: la tablet es una instalación independiente. El puente con la
  PC es **exportar `.md` con “Guardar copia…”** y **respaldar/restaurar en
  `.zip`** (el `.zip` móvil también se restaura en desktop). Ver
  [§9](#9-exportar-la-historia-clínica) y [§10.4](#104-respaldos).
- **Dictado**: usa el dictado nativo del teclado de Android; el módulo de
  dictado propio no está incluido.
- **Solicitudes**: “Imprimir / PDF” abre el diálogo nativo de Android para
  guardar como PDF o imprimir.
- **Botón atrás** del sistema cierra menús/modales o vuelve; no cierra la
  app desde pantallas internas.
- **Fichio Vet en Android** todavía no está compilado (solo Care).

<!-- CAPTURA: 02-instalacion — Icono de Fichio en el menú de aplicaciones de Windows o el gestor de paquetes -->

---

## 3. Primer inicio: administrador y frase semilla

Al abrir Fichio por primera vez la instalación está vacía.

### 3.1 Crear el primer administrador

1. Aparece **"🌱 Crear Primer Administrador"**.
2. Elegí un **usuario** (ej. `admin_principal`) y una **contraseña de mínimo
   8 caracteres**.
3. Botón **"Crear Administrador"** — entra directo al sistema.

> ℹ️ Esta cuenta es la **dueña de la gestión técnica**: da de alta al resto
> del equipo, resetea contraseñas y rota la frase semilla. **No hay
> registro libre después**: todos los demás usuarios los crea el
> administrador.

<!-- CAPTURA: 03-crear-admin — Formulario "Crear Primer Administrador" -->

### 3.2 La frase semilla (muy importante)

La app te pide configurar la **frase semilla de 6 palabras**. Es el respaldo
maestro: si algún día se olvida **toda** la contraseña, esa frase es la única
forma de recuperar los datos.

1. **"Generar Frase Semilla"** — la app muestra 6 palabras.
2. 📝 **Anotalas en papel** (no fotos, no archivos, no WhatsApp). Si perdés la
   frase y la computadora se daña, **los datos son irrecuperables**.
3. **"Continuar"** → re-escribí las 6 palabras para verificar →
   **"Verificar"**.
4. Listo: **"¡Frase Verificada!"**

<!-- CAPTURA: 04-frase-semilla — Pantalla "Tu Frase Semilla" con las 6 palabras (usar palabras de ejemplo, NUNCA una frase real) -->

> 🔒 La frase **no se guarda en ningún lado**: solo existe en tu papel y en la
> RAM mientras usás la app. Si alguien la tiene, tiene acceso a los datos —
> tratala como dinero en efectivo.

---

## 4. Conocé la pantalla principal

<!-- CAPTURA: 05-pantalla-principal — Vista con Perfil o Paciente abierto, mostrando header y pestañas -->

**Arriba (header)**:

- **Fichio Care / Fichio Vet** + tu rol.
- **"Usuario: …"** y el botón **"🔒 Cerrar"** (cierra la bóveda: borra las
  claves de la memoria — siempre cerrá al terminar).
- **"Bloqueo: 15 min"**: elegí a los cuántos minutos de inactividad se
  bloquea la bóveda (5–60). A los 60 s te avisa; si no respondés, cierra la
  sesión y borra las llaves. (El selector se muestra en pantallas anchas; en
  pantallas chicas/tablet queda oculto y se usa el valor guardado.)

<!-- CAPTURA: 06-drawer — Menú lateral abierto mostrando los items del rol administrador -->

**Menú lateral (☰)** según tu rol:

| Rol | Menú |
|---|---|
| **Administrador** | Usuarios · Admisión de Pacientes · Auditoría · Frase Semilla · Respaldos · Módulos |
| **Asistente** | Admisión de Pacientes |
| **Profesional** | Perfil · Paciente · Historia Clínica · Solicitudes* · Entries |
| **Paciente** | Mi Perfil (solo cambio de contraseña — no ve datos clínicos) |

*Solicitudes aparece si el módulo está activo. En el menú lateral está el
botón **🌙 / ☀️** para cambiar tema oscuro / claro.

Los profesionales trabajan en **4 pestañas** (o **5** con el módulo de
Solicitudes activo): **Perfil** 👨🏻‍⚕️ · **Paciente** 👤 · **Historia
Clínica** 📋 · **Solicitudes** 🧪 · **Entries** ⏱️.

Al pie del menú lateral (y también en la pantalla de login) figura la
**versión instalada**, ej. `Fichio Care v0.5.0`. Si hacés clic se abre
**Acerca de**: versión, licencia y el link a las descargas.

---

## 5. Tu perfil profesional

Pestaña **Perfil** → **"👨🏻‍⚕️ Datos del profesional"** → botón **"Editar"**.

- **Identidad Clínica**: Nombre completo, Profesión (lista: Médico/a,
  Enfermero/a, Lic. en Psicología, Kinesiólogo/a, …), Especialidad.
- **Matrículas Profesionales**: Número (ej. `MP-12345`) y Jurisdicción
  (ej. `Córdoba`); podés agregar varias con **"+ Agregar matrícula"** (la
  primera es la principal).
- **Datos de Contacto**: domicilio, ciudad, país, teléfono de consultorio,
  correo, sitio web / agenda.
- **"Guardar Perfil"**.

Abajo está **"🔒 Seguridad — Cambiar contraseña"**: contraseña actual +
nueva (mínimo 8) + repetir → **"Cambiar Contraseña"**. Tu frase semilla **no
se ve afectada** por este cambio.

> ⚠️ **Completá nombre, profesión y matrícula antes de crear entries**: si
> no, la pestaña Entries te lo pide con un botón **"Completar mi perfil"**.

<!-- CAPTURA: 07-perfil — Perfil profesional en modo edición con matrículas -->

---

## 6. Pacientes: alta y búsqueda

Pestaña **Paciente** (profesionales) o **Admisión de Pacientes**
(administrador / asistente). A la izquierda está el **"Padrón de Pacientes"**.

<!-- CAPTURA: 08-admision — Padrón con lista de pacientes a la izquierda y formulario a la derecha -->

### Buscar

- **"Buscar por nombre, teléfono..."**: búsqueda por texto.
- **"DNI / Documento exacto..."** 🔍 (en Vet: **"N° Registro / Microchip
  exacto..."**): búsqueda **exacta por el documento** (ideal para
  recepción — encuentra siempre al paciente correcto, sin coincidencias
  parciales). El nombre del campo lo define cada perfil.

### Crear una ficha

1. Botón **"➕ Nuevo"** (arriba del listado) → formulario
   **"Nuevo Paciente"**.
2. Completá los campos (para **Fichio Care**): Nombre, Apellido,
   **DNI / Documento** (obligatorio), Fecha de Nacimiento, Teléfono,
   Correo, Dirección, Ciudad, Provincia, Seguro Salud, Afiliado y — si
   corresponde — el grupo **Responsable - Tutor**. *En Fichio Vet los
   campos son otros: ver [§13](#13-diferencias-de-fichio-vet).*
3. **"Crear y Cifrar"** → aparece `✅ Creado: ID=…`.
   Si el documento ya pertenece a otra ficha, la app **no crea un
   duplicado**: te avisa y te sugiere buscarla en el padrón.

### Editar o seleccionar

- Clic en un paciente de la lista: lo **seleccionás** y su **ficha aparece
  en el panel derecho** (solo lectura — los campos sin dato muestran "—").
  Queda además activo para la Historia Clínica y las Entries.
- ✏️ **"Editar"** (arriba a la derecha de la ficha): carga el formulario →
  cambios → **"Guardar Cambios"** (o **"Cancelar Edición"**, que vuelve a
  la ficha de solo lectura). Al guardar queda registrado **quién y cuándo**
  modificó la ficha (el cambio aparece en Auditoría con los nombres de los
  campos, sin valores). Si cambiás el **DNI**, la app actualiza el índice
  de búsqueda; si ya existe en otra ficha, rechaza el cambio.
- **"➕ Nuevo"** (arriba del listado): formulario en blanco para dar de
  alta otro paciente — también sale de una edición en curso.

### Acceso del paciente a la app (administrador / asistente)

Con una ficha seleccionada (o mientras la editás) aparece
**"🎟️ Acceso del paciente"**:

- **"Dar acceso al paciente"** → Usuario + Contraseña temporal (mínimo 8) →
  **"Otorgar"**. Esa persona podrá entrar con rol `paciente`
  ([§11](#11-acceso-y-recuperación)).
- Para quitarlo: desactivalo desde **Usuarios** (no se borra nada).

<!-- CAPTURA: 09-acceso-paciente — Bloque "🎟️ Acceso del paciente" con el formulario -->

---

## 7. Entries: el registro clínico

Las **entries** son la evolución clínica: inmutables, cifradas y firmadas.
Se crean desde la pestaña **Entries** (con un paciente seleccionado).

> ℹ️ Si no tenés perfil completo te lo pide antes (ver [§5](#5-tu-perfil-profesional)).

### Crear una entry

<!-- CAPTURA: 10-nueva-entry — Formulario de Nueva Entry con las 4 categorías -->

1. Pestaña **Entries** → botón **"Nueva Entry"**.
2. Elegí la categoría:

   | Botón | Para qué sirve |
   |---|---|
   | **Nota SOAP** | Evolución estructurada: **S**ubjetivo, **O**bjetivo, **A**nálisis/Evaluación, **P**lan |
   | **Alergia** | Sustancia, tipo de reacción (Leve / Moderada / Severa / Anafilaxia), descripción |
   | **Medicación** | Medicamento, dosis, frecuencia, vía de administración, observaciones |
   | **Diagnóstico** | Diagnóstico, código CIE-10, estado (Activo / En tratamiento / Resuelto / Crónico) |

3. **Título** (resumen) y **Estado** (Activo / Resuelto / Completado) +
   los campos de la categoría.
4. **"Crear Entry"**.
5. Para volver a la lista: **"Ver Timeline"** (el formulario se cierra con
   el mismo botón que lo abrió).

### Dictado por voz (solo notas SOAP, desktop)

Si un administrador activó **Admin → Módulos → “Dictado por voz (SOAP)”** y
estás cargando una **Nota SOAP**, cada campo **S / O / A / P** muestra un
botón de micrófono:

1. Clic en el micrófono del campo → hablás en español; ves el texto parcial
   en vivo ("Preparando dictado…", "Escuchando…", "Transcribiendo…").
2. Clic en **detener** (cuadrado) → el texto final se inserta en el campo
   (en la posición del cursor o reemplazando la selección). La **✕** cancela
   el dictado sin insertar.
3. Revisá/corregí el borrador antes de **“Crear Entry”**: el dictado nunca
   firma ni envía la entry solo.

El audio se procesa **on-device** (tinyasr) y vive solo en memoria; nunca
sale del equipo ni se guarda en disco. El texto se descarta si cambiás de
paciente/categoría, cerrás el formulario o la bóveda se bloquea. En Android
**no** está el módulo: usá el micrófono del teclado nativo.

### Leer y filtrar

<!-- CAPTURA: 11-timeline — Timeline con filtros de categoría, búsqueda y una entry desplegada -->

- Filtros: **📊 Todas · 📋 SOAP · ⚠️ Alergias · 💊 Medicación · 🏥
  Diagnóstico**.
- Búsqueda **"Buscar por título..."** (se actualiza mientras escribís).
- **"Cargar más (N cargadas)"** si hay muchas.
- Clic en una card: se despliega con el contenido completo
  (en SOAP: `S — Subjetivo`, `O — Objetivo`, …).

### Firma

Cada card muestra **"Firmado: {nombre} · {profesión}"** y:

- ✅ **Verificada** — la firma digital coincide con la clave del autor.
- ⚠️ **Sin verificar** — la entry fue creada antes del histórico de claves o
  hay un problema de integridad. **Reportalo**.

> 🔒 Las entries **no se pueden editar ni borrar**. Si te equivocaste, creá
> una nueva entry que deje constancia (ej. "Corrección de nota del …").

---

## 8. Historia Clínica: la ficha del paciente

Pestaña **Historia Clínica** — vista unificada del paciente seleccionado.

<!-- CAPTURA: 12-historia-clinica — Vista Historia Clínica con el bloque de alergias y el historial SOAP -->

- **Izquierda**: buscador de pacientes **"Buscar por nombre, DNI /
  Documento o teléfono..."** (elegí acá a quién mirar).
- **Encabezado del paciente**: nombre, documento, edad, la **última
  modificación** (fecha y usuario que la guardó) y, al desplegar, los datos
  de contacto (teléfono, correo, dirección, seguro/afiliado, tutor…).
- **⚠️ Alergias** (siempre visible): lista las alergias registradas con su
  severidad y quién la firmó — **"Ninguna registrada"** en verde si no hay.
  Es el primer dato clínico que se mira antes de atender.
- **"Historial — Notas SOAP"**: las evoluciones SOAP en orden cronológico
  inverso. Si está vacío: *"Se crean desde la pestaña Entries"*.

### Solicitudes de estudios (pestaña Solicitudes)

Módulo opcional activado por el administrador (**Admin → Módulos → “Solicitud
de estudios complementarios”**). Con un paciente seleccionado:

1. Pestaña **Solicitudes** → **“Mis templates”** para crear/editar tus
   plantillas (nombre + lista de estudios, p. ej. “Laboratorio general”).
2. **“Nueva”** → elegí un template (tildá los estudios) o cargá título y
   estudios a mano → completá **Diagnóstico / indicación** y **Notas** →
   **“Emitir solicitud”**.
3. En la lista, **“Ver / Imprimir”** abre la vista previa con:
   **“Imprimir / PDF”** (diálogo del sistema: guardar como PDF o impresora;
   en Android es el diálogo nativo de impresión), **“Descargar .md”**,
   **“Descargar .html”** y **“Compartir”** si el sistema lo soporta.
4. No hay reimpresión ni edición: si necesitás otro documento, emití una
   solicitud nueva.

La solicitud es autocontenida (guarda los ítems tildados + diagnóstico +
notas cifrados en la DB propia del módulo); el resultado del estudio lo
cargás como una entry normal en el Core.

---

## 9. Exportar la historia clínica

Para entregar, archivar o pedir una segunda opinión.

<!-- CAPTURA: 13-export — Botón "Exportar .md" con el banner de éxito debajo -->

1. Seleccioná el paciente → pestaña **Entries**.
2. **"Exportar .md"**.
3. Aparece un banner: `Exportado: {archivo} (N entries) ✓ firmado · sha256 …`
4. En **desktop**, **"Revelar en carpeta"** abre la carpeta con el archivo.
   En **Android**, **"Guardar copia…"** abre el selector de archivos (SAF)
   para guardar el `.md` en Descargas/Drive/etc. — queda “copia guardada ✓”.

El archivo Markdown incluye: filiación, perfil profesional, resumen por
categoría, todas las entries con su estado de firma, un **SHA-256** al pie y
una **firma digital Ed25519** del documento completo — cualquiera puede
verificar que no fue alterado.

> 📁 Los export se generan en la carpeta de datos de la app, en una subcarpeta
> `exports/` con nombre y fecha; en Android usá “Guardar copia…” para
> sacarlos de ahí a una ubicación accesible. **El archivo contiene datos
> clínicos en claro** (para ser leído): tratalo como un papel de la historia
> clínica.

---

## 10. Administración

Rol **administrador** — menú lateral.

### 10.1 Usuarios

<!-- CAPTURA: 14-usuarios — Panel "Gestión de Usuarios" con la tabla y el formulario de nuevo usuario -->

**"Gestión de Usuarios"** — *alta, baja lógica y recuperación de
contraseñas; el historial nunca se borra.*

- **"+ Nuevo usuario"** → usuario, contraseña (mínimo 8) y **Rol**:
  - **Profesional** (médico, enfermero, kinesiólogo… — crea entries)
  - **Asistente** (recepción / altas — solo admisión de pacientes)
  - **Administrador** (gestión técnica)
  - **Paciente** (acceso limitado a su cuenta)
  - → **"Crear usuario"**.
- Tabla: Usuario · Rol · Estado (● Activo / ● Desactivado) · Último acceso ·
  Acciones.
- **"Desactivar"**: baja lógica — el usuario deja de entrar pero **nada se
  borra** (no podés desactivarte a vos mismo).
- **"Reset contraseña"**: regenera la bóveda del usuario. Avisa que su
  clave de firma cambia: **las entries anteriores siguen verificándose** y
  las nuevas usan la clave nueva. La contraseña vieja deja de servir.

### 10.2 Auditoría

**"📋 Auditoría"** — registro de acciones sensibles y accesos (últimos 200):
Fecha · Acción · Ejecutada por · Sobre · Detalle. Acciones típicas: *Alta
de usuario*, *Baja de usuario*, *Contraseña reseteada*, *Frase semilla
rotada*, *respaldos*, *Inicio de sesión*.

Arriba de la tabla, la app muestra si la **cadena de integridad** de la
auditoría está verificada. Si dice que está rota, no confíes en ese registro
y restaurá un respaldo verificado.

> ℹ️ La auditoría guarda **solo nombres de acciones y campos — nunca datos
> clínicos ni contraseñas**.

### 10.3 Frase Semilla (rotación)

<!-- CAPTURA: 15-rotar-seed — Panel de rotación con los 2 pasos -->

Para cambiar la frase vieja por una nueva:

1. **"Generar frase nueva"**.
2. 📝 **1. Anotá esta frase en papel** (¡todavía no está aplicada!).
3. **2. Re-escribí la frase** para confirmar → **"Confirmar rotación"**.
4. **"Frase semilla rotada. La frase anterior quedó invalidada."**

> ⚠️ **La rotación recién se aplica al confirmar**: hasta ese paso la frase
> vieja sigue sirviendo. Si no anotás la nueva, quedás sin recuperación.

### 10.4 Respaldos

<!-- CAPTURA: 16-respaldo — Panel de Respaldos con el resumen del manifest y los botones -->

**Generar respaldo**: **"Generar respaldo…"** → en desktop elegí una carpeta
(disco externo o nube) y se crea `respaldo-fecha` con la base, vaults y
claves, más un `manifest.json` con huella SHA-256 de cada archivo. En
**Android** se crea un único archivo **`.zip`** con el mismo contenido y se
guarda donde elijas con el selector del sistema (SAF: Descargas/Drive…).
Guardalo junto a tu frase semilla.

**Restaurar respaldo**: en desktop podés **"Elegir carpeta de respaldo…"**
o **"Elegir archivo .zip…"**; en Android **"Elegir archivo de respaldo
(.zip)…"** (el `.zip` móvil también se restaura en desktop). Se muestra el
resumen (fecha, versión, `integridad ✓ · firma ✓`) → **"Restaurar y cerrar
sesión"**. La app también verifica el **sello de auditoría** del respaldo:
si la cadena de eventos no coincide con el manifest firmado, bloquea la
restauración. La app cierra la sesión y te deja en la pantalla de entrada:
entrá con una **contraseña del respaldo** (o la frase semilla).

**Recordatorio**: el panel muestra la fecha del **último respaldo** (y
cuántos hay registrados en este equipo). Si pasaron **7 días** o nunca se
generó uno, aparece un aviso en la parte superior de la app, en cualquier
pestaña, con el botón **"Ir a Respaldos"**. El aviso desaparece al generar
un respaldo nuevo.

> ⚠️ Restaurar **reemplaza todos los datos actuales** por los del respaldo.
> Usalo para recuperarte de un problema, no para "deshacer" cambios.

### 10.5 Módulos

**"Módulos"** — solo administrador. Lista los módulos incluidos en este
binario con su estado (**Activo / Inactivo**), versión, ID y roles
habilitados.

- **“Solicitud de estudios complementarios”**: habilita la pestaña
  **Solicitudes** para los profesionales ([§8](#8-historia-clínica-la-ficha-del-paciente)).
- **“Dictado por voz (SOAP)”**: habilita el micrófono en los campos SOAP de
  `EntryForm` ([§7](#7-entries-el-registro-clínico)). Solo está en
  desktop; en Android no aparece.
- **Activar / Desactivar** oculta o muestra el módulo sin borrar su base de
  datos. El binario **Free** no incluye módulos.

---

## 11. Acceso y recuperación

### Entrar

**"🔑 Iniciar Sesión Core"** → Usuario + Contraseña → **"Ingresar al
Sistema"**. Si la instalación pide la **frase semilla** (primer ingreso de
ese usuario o si se perdió el wrap), tipeala → **"Desbloquear con Seed"**.

### Si olvidaste tu contraseña

- **Si sos un usuario normal**: pedile al **administrador** que te haga
  **"Reset contraseña"** desde Usuarios ([§10.1](#101-usuarios)).
- **Si sos el administrador y olvidaste TODO**: en la pantalla de login,
  **"¿Olvidaste la contraseña? → Recuperar con frase semilla"** → frase de
  6 palabras + nueva contraseña → **"Restablecer y entrar"**.
  - ⚠️ Resetea la contraseña del administrador y **queda registrado en la
    auditoría**. Requiere la frase del papel.

### Rol Paciente

Quien entra con rol `paciente` ve **solo "👤 Mi Cuenta"**: su usuario, rol y
cambio de contraseña. **No ve entries ni fichas** — ni siquiera las suyas
(en esta beta).

<!-- CAPTURA: 17-paciente-vista — Vista del rol paciente ("Mi Cuenta") -->

---

## 12. Reportar problemas

- **Issues**: https://github.com/enrique-carbo/historia-clinica-tauri/issues
  (o directo al equipo del beta).
- Incluí: qué hiciste, qué esperabas, qué pasó, tu sistema operativo y la
  **versión de la app** (abajo del menú lateral, o en el login).
- 🔒 **El repo es público**: **nunca subas capturas ni datos de pacientes
  reales**. Para probar, usá datos de prueba mientras avanza la beta.
- ¿Falta algo en esta guía? Contanos y la agregamos.

---

## 13. Diferencias de Fichio Vet

Fichio Vet es el **mismo producto** con:

- Otro nombre: el header dice **Fichio Vet**, y tiene base de datos
  propia (podés tener Care y Vet en la misma PC).
- **Campos distintos en la ficha del paciente**: en Vet no hay DNI,
  Seguro Salud ni Afiliado, y **el teléfono y el correo van dentro del
  grupo del tutor** (no tienen campos propios):

  | Campo Vet | Detalle |
  |---|---|
  | Apellido / Tutor | apellido del animal o del tutor |
  | Especie | Perro, Gato, Ave, Roedor, Conejo, Reptil, Otro |
  | Raza · Sexo | — |
  | **N° Registro / Microchip** | el "documento" del paciente |
  | Responsable - Tutor | grupo con **nombre, teléfono y correo** del tutor |

- La búsqueda de documentos en Vet usa el label del perfil:
  **"N° Registro / Microchip exacto..."**.
- Todo lo demás — entries, SOAP, dictado por voz, solicitudes, export,
  respaldos, auditoría, roles y módulos — es **idéntico**. El APK Android
  debug actual es **solo Fichio Care**; Vet en Android queda pendiente.

---

## 14. Buenas prácticas de seguridad

1. **Respaldá cada semana** (Administración → Respaldos) y guardá el
   respaldo **en otro lugar** que la PC: disco externo o nube.
2. **Frase semilla en papel**, en un lugar seguro (no en la PC ni en el
   celular). Podés guardarla en una caja de seguridad.
3. **Cerrá la bóveda** ("🔒 Cerrar") al terminar la jornada — sobre todo en
   consultorios con recepción compartida.
4. **Contraseñas de mínimo 8 caracteres** y una por usuario (nada de
   compartir).
5. **Antes de actualizar** a una versión nueva: respaldá primero.
6. **Perder contraseña + frase semilla + respaldos = los datos no se pueden
   recuperar, por diseño** (están cifrados con algo que nadie más tiene).
   No es un bug: es la misma garantía que los protege.
7. **Sin antivirus/archivos que bloqueen**: si Windows se queja al instalar,
   es la falta de certificado comercial — ver [§2](#2-instalación).
8. **Auto-lock y step-up**: la bóveda se bloquea sola por inactividad (te
   avisa 60 s antes). Resetear la contraseña de otro usuario, rotar la frase
   semilla o restaurar un respaldo piden tu contraseña otra vez, aunque la
   sesión esté abierta: es una segunda verificación, no un error.
9. **Intentos fallidos de login**: después de 5 intentos seguidos, la app
   pide esperar unos segundos (y el tiempo crece si insistís). Es normal:
   esperá y volvé a intentar con la contraseña correcta.
10. **Dictado por voz (desktop)**: el audio se procesa en tu equipo y nunca
    se guarda ni sale a la red; el texto queda como borrador editable y solo
    se firma si creás la entry.

---

## 15. Glosario

| Término | Qué significa |
|---|---|
| **Bóveda (vault)** | Tu llave privada de firma, cifrada con tu contraseña. "Cerrar bóveda" = borrar las llaves de la memoria. |
| **DataKey** | La llave que cifra todos los datos clínicos de la instalación. Vive solo en la memoria mientras hay sesión. |
| **Entry** | Un registro clínico inmutable (SOAP, alergia, medicación o condición), cifrado y firmado. |
| **Firma digital** | Sello criptográfico que demuestra quién creó la entry y que no fue alterada. Se muestra como *Verificada* / *Sin verificar*. |
| **Frase semilla** | Las 6 palabras en papel que permiten recuperar el acceso si se pierden todas las contraseñas. |
| **Blind index** | Índice que permite buscar por el documento **exacto** (DNI / Microchip) sin que esté guardado en claro. |
| **Respaldo** | Copia cifrada de la base + claves con manifiesto de integridad (SHA-256): carpeta en desktop, `.zip` en Android. |
| **Admisión** | Pantalla de alta / edición / selección de pacientes. |
| **Módulo** | Funcionalidad opcional activable por instalación (Solicitudes, Dictado por voz); se apaga sin borrar sus datos. |
| **Solicitud** | Pedido de estudios complementarios autocontenido del paciente, con checklist + diagnóstico + notas; se imprime o guarda como PDF. |

---

*Guía de Fichio v0.5.0 — beta. Si encontrás una discrepancia entre esta
guía y la app, reportala: la app manda, esta guía se corrige.*
