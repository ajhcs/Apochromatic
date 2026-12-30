# Apochromatic's interface text in English, the source for every other language.
#
# Each line is `key = text`. Keys stay the same in every language; only the
# text after `=` is translated. `{ $name }` is a value Apochromatic fills in, such
# as a page number or a file name; keep it, and move it where the
# language needs it. Plural and other variants use Fluent's selectors:
# https://projectfluent.org/fluent/guide/selectors.html
#
# Sections follow the parts of the interface. Keys shared by several
# parts are under "Common".

## Language

# This language's name in itself, as the Settings language list shows it,
# such as English, Deutsch or עברית.
language-name = Español

## Common

common-cancel = Cancelar
common-close = Cerrar
common-save = Guardar

## Settings

settings-title = Ajustes
settings-appearance = Apariencia
settings-windows = Ventanas
settings-default-app = App predeterminada
settings-default-app-note = Haz que Apochromatic sea la app que abre PDF, imágenes, dibujos SVG y archivos Markdown.
settings-default-app-note-windows = Windows solo permite elegir las apps predeterminadas en su propia Configuración. Esto abre allí la página de Apochromatic.
settings-default-app-note-macos = macOS te pide confirmar cada tipo: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP y AVIF.
settings-default-app-status = { $set } de { $total } tipos de archivo se abren con Apochromatic.
settings-default-app-button = Establecer como predeterminada
settings-default-app-button-windows = Abrir Configuración
settings-default-app-no-entry = La entrada de escritorio de Apochromatic no está instalada, así que el sistema no puede abrir archivos con ella. Instala Apochromatic desde un paquete o con scripts/install.sh.
settings-default-app-no-bundle = Abre Apochromatic desde Apochromatic.app para establecerla como predeterminada.
settings-default-app-failed = No se pudo establecer Apochromatic como predeterminada: { $error }
settings-storage = Almacenamiento
settings-version = Apochromatic { $version } ({ $build })
settings-version-development = Apochromatic { $version } (versión de desarrollo, { $build })

## Markup toolbar

markup-tool-select = Seleccionar
markup-tool-area = Selección rectangular
markup-tool-sketch = Boceto
markup-tool-draw = Dibujar
markup-tool-mark = Marcar
markup-tool-notation = Tinta
markup-pdf-text = Texto del PDF
markup-notation-help = Selecciona primero el texto o arrastra el puntero por la página.
markup-notation-drag = Arrastra el puntero por la imagen para añadir una marca.
markup-notation-bracket = Corchetes
markup-notation-crossed-off = Tachar con una X
markup-notation-circle = Círculo
markup-notation-box = Recuadro
markup-tool-shapes = Formas
markup-tool-text-box = Cuadro de texto
markup-tool-note = Comentar
markup-comments-help = Haz clic para fijar, arrastra para marcar un área o elige texto primero.
markup-comments-place = ¿Dónde guardar los comentarios?
markup-comments-local = Archivo local
markup-comments-local-help = El PDF no cambia. Vuelve a abrirlo aquí.
markup-comments-pdf = En el PDF
markup-comments-pdf-help = Quien tenga el PDF podrá leerlos.
markup-review-failed = No se pueden usar los comentarios locales. { $error }
markup-finish-comment = Primero guarda o cancela tu comentario.
markup-comment-saving = Tu comentario aún se está guardando. Puedes seguir leyendo. Podrás volver a editar cuando termine.
pdf-close-unsaved = ¿Cerrar sin guardar los cambios?
markup-copy-combined = Copiar marcas del PDF y comentarios locales
markup-copy-pending = Las marcas han cambiado. Vuelve a copiarlas en un momento.
markup-review-unsaved = Se ha guardado el PDF, pero no se ha podido actualizar el archivo de comentarios. Vuelve a intentarlo antes de cerrar para conservar el acceso a tus comentarios locales.
markup-retry = Reintentar
pages-local-copy = Se han copiado las páginas. Los comentarios locales siguen vinculados al PDF original.
markup-copy-marks = Copiar marcas
markup-marks-copied = { $count ->
    [one] Se ha copiado { $count } marca
    [many] Se han copiado { $count } marcas
   *[other] Se han copiado { $count } marcas
}
markup-no-marks = No hay marcas para copiar
markup-marks-failed = No se han podido leer las marcas
pages-redact-marking = Aún se está marcando el texto seleccionado. Vuelve a intentarlo en un momento.
# Opens the menu of saved signatures (a verb).
markup-tool-sign = Firmar
# A verb: the tool that marks areas to black out.
markup-tool-redact = Censurar
# A short button next to the Redact tool; its tooltip is markup-apply-redactions.
markup-apply = Aplicar
markup-apply-redactions = Aplicar censuras
markup-shape-style = Estilo de forma
markup-border-color = Color del borde
markup-fill-color = Color de relleno
markup-text-style = Estilo de texto
markup-text-bold = Negrita
markup-text-italic = Cursiva
markup-text-box-color = Color del cuadro
markup-delete = Eliminar
markup-undo = Deshacer
markup-redo = Rehacer

## Markup menus

markup-shape-rectangle = Rectángulo
markup-shape-rounded-rectangle = Rectángulo redondeado
markup-shape-oval = Óvalo
markup-shape-line = Línea
markup-shape-arrow = Flecha
markup-shape-star = Estrella
markup-shape-polygon = Polígono
markup-shape-speech-bubble = Bocadillo
# A shape that magnifies the part of the page under it.
markup-shape-loupe = Lupa
# A shape that darkens the page around it.
markup-shape-mask = Máscara
# Ways to mark text; also shown in the notes sidebar for marks without text.
markup-style-highlight = Resaltado
markup-style-underline = Subrayado
markup-style-strikethrough = Tachado
markup-style-squiggly = Ondulado
# Menu section headings.
markup-menu-color = Color
markup-menu-font = Tipo de letra
markup-menu-size = Tamaño
markup-menu-alignment = Alineación
# A line thickness; $width is a number of points (1/72 inch).
markup-line-width = { $width } pt
markup-dashed = Discontinua

## Notes

# The heading of a note being edited, when it has no author, and the
# notes sidebar's name for an empty note.
markup-kind-note = Nota
markup-kind-text-box = Cuadro de texto
markup-kind-stamp = Sello
markup-kind-redaction = Censura
markup-kind-shape = Forma
# Tooltips on a note being edited.
markup-note-delete = Eliminar nota
markup-note-done = Listo
markup-note-placeholder = Añade un comentario…
markup-notes-empty = No hay resaltados ni notas
markup-notes-empty-hint = Aquí aparecen los resaltados, las notas y los cuadros de texto.
# Above each entry in the notes sidebar; $page is the page's label, such as 3 or iv.
markup-notes-page = Página { $page }

## Markup errors

# $error is one of the lowercase reasons below, or a technical message.
markup-change-failed = No se ha podido cambiar el documento: { $error }
markup-copy-area-failed = No se ha podido copiar el área: { $error }
# Reasons placed in the messages above and in drag-area-failed.
markup-document-closed = el documento se ha cerrado
markup-render-area-failed = no se ha podido representar el área
markup-copy-stopped = la copia se ha detenido

## Signatures

signature-menu-empty = Aún no hay firmas.
signature-delete = Eliminar firma
signature-create = Crear firma…
signature-dialog-title = Crear firma
# Tabs of the Create Signature dialog: ways to make a signature.
signature-tab-draw = Dibujar
signature-tab-type = Escribir
signature-tab-image = Imagen
signature-draw-hint = Firma sobre la línea con el ratón, el lápiz o el trackpad.
# The placeholder of the field where a signature is typed, and its preview.
signature-your-name = Tu nombre
signature-image-hint = Elige una foto o un escaneo de tu firma sobre papel blanco.
signature-choose-image = Elegir imagen…
# Placeholder of the field naming the signature in the library.
signature-description = Descripción, como Nombre completo o Iniciales
# Clears the drawing, typed name or image.
signature-clear = Borrar
# The color the signature is drawn or typed in.
signature-ink = Tinta
# The pen's width, for drawing.
signature-thickness = Grosor
signature-sign-first = Firma primero y luego guarda.
# The name a signature gets when the user gives none; $number counts up from 1.
signature-default-name = Firma { $number }
# $error is one of the lowercase reasons below, or a technical message.
signature-change-failed = No se han podido cambiar las firmas: { $error }
# Reasons shown in the dialog or placed in signature-change-failed. HOME is
# the name of a setting and stays as it is.
signature-no-data-folder = no hay carpeta de datos: HOME no está definido
signature-removing-stopped = la eliminación se ha detenido
signature-saving-stopped = el guardado se ha detenido
signature-reading-stopped = la lectura se ha detenido
signature-not-an-image = ese archivo no es una imagen que Apochromatic pueda leer
signature-no-frames = la imagen no tiene fotogramas
signature-not-found = no se ha encontrado ninguna firma en la imagen

## Dragging

drag-pages-need-document = Las páginas se pueden soltar en un documento.
drag-image-unsupported = Apochromatic no puede abrir esta imagen.
# $error is a lowercase reason or a technical message.
drag-area-failed = No se ha podido arrastrar el área: { $error }
drag-pages-failed = No se han podido arrastrar las páginas: { $error }
drag-start-failed = No se ha podido empezar a arrastrar.
# File names for pages dragged out to a file manager; ".pdf" is added
# after them. $name is the document's file name without its extension;
# $page, $first and $last are page labels, such as 3 or iv.
drag-file-pages = Páginas
drag-file-one-page = { $name } (página { $page })
drag-file-page-range = { $name } (páginas { $first }–{ $last })
# File name, before ".png", for an image annotation dragged to an image
# window's sidebar and saved in Downloads.
drag-file-image = Imagen
# Asked when PDF files are dropped on a document's page. $name is a
# file name; $count is 2 or more.
drop-pdf-title = ¿Añadir a este documento?
drop-pdf-body = ¿Añadir “{ $name }” al final de este documento o abrirlo en su propia ventana?
drop-pdfs-body = { $count ->
    [one] ¿Añadir este PDF al final de este documento o abrirlo en su propia ventana?
   *[other] ¿Añadir estos { $count } PDF al final de este documento o abrirlos en sus propias ventanas?
}
drop-pdf-add = Añadir al final
drop-pdf-open = Abrir por separado

## PDF window

pdf-opening = Abriendo…
pdf-open-failed = Apochromatic no puede abrir este documento
pdf-no-pages = El documento no tiene páginas.
# Shown after "Could not save:" and similar when the window closed first.
pdf-document-closed = el documento se ha cerrado
pdf-keep-original-failed = no se ha podido conservar la versión original: { $error }
pdf-save-failed = No se ha podido guardar: { $error }
pdf-nothing-to-paste = No hay nada que pegar.
# Shown after an error prefix when pasting was interrupted.
pdf-pasting-stopped = el pegado se ha detenido
pdf-file-dialog-failed = No se ha podido mostrar el diálogo de archivos: { $error }
pdf-bookmarks-no-home = No se pueden guardar los marcadores: HOME no está definido
pdf-bookmarks-save-failed = No se han podido guardar los marcadores: { $error }
# Title of a bookmark on a page outside any table of contents entry;
# $page is the page's label, usually its number.
pdf-bookmark-page = Página { $page }

# Password prompt. $name is the file name.
pdf-password-protected = “{ $name }” está protegido con contraseña
pdf-password = Contraseña
pdf-password-wrong = Contraseña incorrecta. Vuelve a intentarlo.
# Button that opens a locked document.
pdf-unlock = Desbloquear

# Toolbar tooltips and labels.
pdf-sidebar = Barra lateral
# After the page number box: "3 of 12". $count is the number of pages.
pdf-page-of = de { $count }
pdf-zoom-out = Reducir
pdf-zoom-in = Ampliar
# The zoom level, such as 150%.
pdf-zoom-percent = { $percent }%
pdf-fit-page = Ajustar a la página
pdf-fit-width = Ajustar al ancho
pdf-actual-size = Tamaño real
pdf-view-continuous = Desplazamiento continuo
pdf-view-single-page = Una página
pdf-view-two-pages = Dos páginas
pdf-undo = Deshacer
pdf-redo = Rehacer
pdf-rotate-left = Girar a la izquierda
pdf-rotate-right = Girar a la derecha
pdf-inspector = Inspector
pdf-markup = Marcación
# Tooltip of the button that opens the export dialog.
pdf-export = Exportar
pdf-settings = Ajustes

# Search field.
pdf-search = Buscar
pdf-search-not-found = No se ha encontrado
pdf-searching = Buscando…
# The match shown, of all matches found.
pdf-search-match = { $current } de { $total }
# The same while the search goes on, so more matches may come.
pdf-search-match-more = { $current } de { $total }+

# Inspector: section headings.
pdf-inspector-file = Archivo
pdf-inspector-document = Documento
# Inspector: fact labels and values.
pdf-inspector-title = Título
pdf-inspector-author = Autor
pdf-inspector-subject = Asunto
pdf-inspector-keywords = Palabras clave
pdf-inspector-created = Creado
pdf-inspector-modified = Modificado
pdf-inspector-application = Aplicación
pdf-inspector-producer = Productor de PDF
pdf-inspector-version = Versión
pdf-inspector-security = Seguridad
pdf-inspector-not-encrypted = Sin cifrar
# $method is the encryption method, such as AES-256.
pdf-inspector-encrypted = Cifrado ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } página
   *[other] { $count } páginas
}
pdf-inspector-page-size = Tamaño de página
# The current page's size in millimetres and inches.
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } in)
pdf-loading = Cargando…

# Sidebar tabs and lists.
pdf-tab-pages = Páginas
pdf-tab-contents = Contenido
pdf-tab-notes = Resaltados y notas
pdf-tab-bookmarks = Marcadores
pdf-no-outline = Sin tabla de contenido
pdf-no-outline-detail = Este documento no tiene índice.
pdf-no-bookmarks = Sin marcadores
# $keys is the shortcut as the platform writes it, such as Ctrl+D.
pdf-no-bookmarks-detail = Pulsa { $keys } para añadir un marcador a una página.
pdf-no-bookmarks-detail-unbound = Las páginas con marcador aparecen aquí.
pdf-remove-bookmark = Eliminar marcador

## Page editing

# Tooltip of the Pages menu button.
pages-menu = Páginas
pages-insert-blank = Insertar página en blanco
pages-insert-file = Insertar desde archivo…
pages-copy = { $count ->
    [one] Copiar página
   *[other] Copiar páginas
}
# $count is the number of pages copied earlier.
pages-paste = { $count ->
    [one] Pegar página
   *[other] Pegar { $count } páginas
}
pages-crop = Recortar a la selección
pages-select-all = Seleccionar todas las páginas
pages-delete = { $count ->
    [one] Eliminar página
   *[other] Eliminar páginas
}
pages-apply-redactions = Aplicar censuras…
pages-no-copied = No hay páginas copiadas que pegar.
pages-copied = { $count ->
    [one] Se ha copiado { $count } página.
   *[other] Se han copiado { $count } páginas.
}
pages-copy-failed = No se han podido copiar las páginas: { $error }
# Shown after an error prefix when reading files was interrupted.
pages-reading-stopped = la lectura se ha detenido
# Shown after a file name when an image dropped among the pages could
# not be read.
pages-image-unreadable = no es una imagen que Apochromatic pueda leer
pages-read-failed = No se ha podido leer el archivo: { $error }
pages-at-least-one = Un documento necesita al menos una página.
pages-crop-needs-area = Primero elige un área con la herramienta de selección rectangular.
pages-change-failed = No se han podido cambiar las páginas: { $error }
pages-no-redactions = No había censuras que aplicar.
pages-redactions-applied = { $count ->
    [one] Se ha aplicado { $count } censura.
   *[other] Se han aplicado { $count } censuras.
}
pages-forget-versions-failed = No se han podido eliminar las versiones anteriores: { $error }
pages-redact-title = ¿Aplicar las censuras?
pages-redact-body = { $count ->
    [one] El texto, las imágenes y los dibujos bajo la marca se eliminan del documento para siempre, y la marca se convierte en un recuadro negro. Esta acción no se puede deshacer, y se eliminan las versiones anteriores de este archivo que Apochromatic conserva.
   *[other] El texto, las imágenes y los dibujos bajo las { $count } marcas se eliminan del documento para siempre, y las marcas se convierten en recuadros negros. Esta acción no se puede deshacer, y se eliminan las versiones anteriores de este archivo que Apochromatic conserva.
}
# Button that applies redactions.
pages-redact-apply = Aplicar

## PDF export

# Heading of the export dialog and title of its file dialog.
pages-export-title = Exportar
pages-export-format = Formato
pages-export-reduce = Reducir el tamaño del archivo (imágenes a 150 ppp)
pages-export-flatten = Acoplar anotaciones y campos de formulario
pages-export-flatten-detail = Las marcas y los campos rellenados pasan a formar parte de las páginas y ya no se pueden editar. Las marcas de censura aún no aplicadas se omiten.
pages-export-encrypt = Cifrar con contraseña
pages-export-password = Contraseña
pages-export-verify-password = Verificar contraseña
pages-export-resolution = Resolución
pages-export-dpi = { $dpi } ppp
pages-export-quality = Calidad
# JPEG quality choices.
pages-export-quality-low = Baja
pages-export-quality-medium = Media
pages-export-quality-high = Alta
pages-export-quality-best = Máxima
pages-export-one-file = Todas las páginas van en un solo archivo.
pages-export-file-per-page = Cada página se guarda en su propio archivo, numerado a partir del nombre que elijas.
pages-export-selected-only = { $count ->
    [one] Solo la página seleccionada
   *[other] Solo las { $count } páginas seleccionadas
}
# Button that opens the file dialog to choose where to export.
pages-export-choose = Exportar…
pages-export-no-password = Introduce una contraseña.
pages-export-password-mismatch = Las contraseñas no coinciden.
# Suggested file name for a whole document exported as PDF; the
# extension is added after it.
pages-export-file-name = { $name } (exportado)
# Suggested file name when the document's own name is unknown.
pages-export-untitled = documento
pages-export-same-file = Exporta a un archivo nuevo; este documento se guarda solo.
pages-export-exporting = Exportando “{ $name }”…
pages-export-done = Se ha exportado “{ $name }”.
pages-export-done-images = Se han exportado { $count } imágenes.
pages-export-failed = No se ha podido exportar: { $error }
# Shown after "Could not export:" when exporting was interrupted.
pages-export-stopped = la exportación se ha detenido

## Start window

# Under the app name in a window with no file open.
app-start-hint = Abre un archivo o suéltalo aquí.
app-start-open = Abrir archivo
app-start-practice = Probar marcación
app-start-practice-tip = Practica con un PDF de ejemplo
# A window title in a development build; $title is the usual title.
app-title-dev = { $title } (desarrollo)
# $kind is one of the app-kind- names below.
app-viewer-missing = { $kind }: este visor aún no está hecho.
app-cannot-open = Apochromatic no puede abrir este tipo de archivo.
app-cannot-read = Apochromatic no puede leer este archivo: { $error }
app-kind-pdf = Documento PDF
# $format is an image format's name, such as Png or Jpeg.
app-kind-image = Imagen { $format }
app-kind-svg = Dibujo SVG
app-kind-markdown = Documento Markdown
app-kind-text = Archivo de texto
app-file-dialog-failed = No se ha podido mostrar el diálogo de archivos: { $error }

## Actions

# Names of actions, shown beside their keyboard shortcuts.
action-open = Abrir
action-settings = Ajustes

## Toolbar

app-toolbar-keep-shown = Mantener visible la barra de herramientas
app-toolbar-auto-hide = Ocultar la barra de herramientas cuando el puntero salga
# The button that shows the toolbar's hidden tools.
app-toolbar-more = Más

## File facts

# Labels in a file's inspector.
app-fact-folder = Carpeta
app-fact-modified = Modificado
# File sizes; $size is a number such as 1.5 or 73.
app-size-bytes = { $count } bytes
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-invalid = Enlace no válido { $uri }: { $error }
app-link-open-failed = No se ha podido abrir { $uri }: { $error }
# Shown after a message such as "Could not paste"; wl-clipboard is a program's name.
app-paste-needs-wl-clipboard = instala wl-clipboard para pegar imágenes
app-copy-needs-wl-clipboard = instala wl-clipboard para copiar imágenes
app-copy-no-pixels = el área no tiene píxeles
# wl-copy is a program's name.
app-copy-no-input = wl-copy no tiene entrada
app-copy-failed = wl-copy ha fallado
app-clipboard-open-failed = No se ha podido abrir el portapapeles: { $error }
app-copy-image-failed = No se ha podido copiar la imagen: { $error }

## Printing

print-failed = No se ha podido imprimir: { $error }
print-stopped = La impresión se ha detenido
print-unavailable = La impresión aún no está disponible en este sistema.
print-no-window = No se ha podido imprimir: no hay ninguna ventana sobre la que mostrar el diálogo de impresión
print-dialog-failed = No se ha podido mostrar el diálogo de impresión: { $error }
# Shown after "Could not print:".
print-job-not-started = la impresora no ha iniciado el trabajo
# Shown after "Could not print:".
print-printer-stopped = la impresora se ha detenido
print-no-dialog = Para imprimir hace falta el diálogo de impresión del escritorio, que viene con un portal de escritorio XDG como xdg-desktop-portal-gtk.
print-no-cups = Solo funciona imprimir en un archivo: las impresoras necesitan CUPS, que no está instalado.
print-cups-stopped = Solo funciona imprimir en un archivo mientras CUPS, el servicio de impresión, no esté en marcha.
print-no-printer = No hay ninguna impresora configurada, así que solo funciona imprimir en un archivo. Añade una en la configuración de impresoras o en localhost:631.
print-not-set-up = Se encontró { $printer } en la red, pero no está configurada, así que es posible que el diálogo de impresión no llegue a ella. Añádela en la configuración de impresoras o en localhost:631.

## File dialogs

dialog-open = Abrir
dialog-filter-all = Todos los archivos compatibles
dialog-filter-pdf = Documentos PDF
dialog-filter-images = Imágenes
dialog-filter-svg = Dibujos SVG
dialog-filter-markdown = Markdown
dialog-filter-text = Archivos de texto
dialog-choose-signatures = Elige la carpeta de firmas
dialog-choose-versions = Elige la carpeta del historial de versiones
dialog-choose-bookmarks = Elige el archivo de marcadores
dialog-choose-picture = Elige una imagen

## Command line

# The text of Apochromatic --help. Keep the option names (-h, --help, -V,
# --version) and "Apochromatic [FILE]..." as they are; reflow the rest freely.
usage-help =
    Uso: Apochromatic [FILE]...

    Visor de archivos universal. Los archivos se abren en ventanas de
    Apochromatic en ejecución, que se inicia si hace falta.

    Opciones:
      -h, --help     Mostrar esta ayuda
      -V, --version  Mostrar la versión


## Settings, continued

settings-language = Idioma
# The first entry of the language list; $language is the language that
# following the system gives, named in itself, such as English.
settings-language-system = Predeterminado del sistema: { $language }
# The language typed into text fields, which can differ from the
# interface's.
settings-input-language = Idioma de entrada
settings-input-language-system = Seguir la distribución del teclado
settings-input-language-note = Define el lado por el que empieza un campo de texto vacío. El texto que escribas mantiene su propia dirección.
# The section for editing text files and Markdown's source.
settings-text-editor = Editor de texto
# The first entry of the editor's font list.
settings-editor-font-system = Tipo de letra de ancho fijo del sistema
# Vim is the name of a text editor; "motions" are its keys for moving
# and editing, which this turns on. Keep "Vim" as it is.
settings-vim = Movimientos de Vim
settings-vim-note = Edita con los modos y las órdenes de Vim: Esc para el modo normal, i para escribir, :w para guardar.

settings-appearance-system = Sistema
settings-appearance-light = Claro
settings-appearance-dark = Oscuro
settings-document-font = Markdown
settings-document-font-note = El texto de los documentos Markdown.
settings-document-font-default = Predeterminado
settings-raw-font = Texto sin formato
settings-raw-font-note = Bloques de código, código en línea, archivos de texto y el código fuente de los archivos Markdown. Solo se muestran los tipos de letra de ancho fijo.
settings-system-accent = Usar el color de acento del sistema
# $theme is the Omarchy theme's name.
settings-omarchy-note = Los colores se crean a partir del color de acento de “{ $theme }”.
settings-system-accent-note = Los colores se crean a partir del color de acento del sistema.
settings-system-accent-none = El sistema no tiene color de acento, así que Apochromatic usa el elegido abajo.
settings-accent-chosen-note = Los colores se crean a partir del color elegido abajo.
settings-auto-hide = Ocultar la barra de herramientas cuando el puntero salga
settings-auto-hide-note = La barra de herramientas flota sobre el documento y se oculta mientras el puntero está fuera de la ventana.
settings-animations = Animaciones
settings-animations-note = Los documentos se deslizan al desplazarse y hacer zoom.
settings-animations-reduced = Desactivadas mientras el sistema pida reducir el movimiento.
settings-corner-radius = Radio de las esquinas
settings-corner-radius-note = Para los diálogos.
# $radius is a whole number of pixels.
settings-corner-radius-value = { $radius } px
settings-storage-signatures = Carpeta de firmas
settings-storage-versions = Carpeta del historial de versiones
settings-storage-bookmarks = Archivo de marcadores
settings-storage-apply = Aplicar
settings-storage-choose = Elegir…
# $file is where the settings file is.
settings-storage-note = Los archivos ya guardados en una ubicación anterior se quedan allí; muévelos para seguir usándolos. Los ajustes de Apochromatic se guardan en { $file }.
settings-save-failed = No se han podido guardar los ajustes: { $error }
settings-no-location = No hay ubicación para los ajustes: HOME no está definido
settings-full-path = Usa una ruta completa, como ~/Documents/Apochromatic.
settings-path-is-folder = { $path } es una carpeta, no un archivo.
settings-folder-missing = No existe la carpeta { $path }. Créala primero o elige otra.
settings-path-is-file = { $path } es un archivo, no una carpeta.
settings-cannot-write = Apochromatic no puede escribir en { $path }: { $error }.

## Export dialog

# Title of the export dialog, and of the save dialog it opens.
export-title = Exportar
# Section headings in the export dialog.
export-format = Formato
export-quality = Calidad
export-size = Tamaño
# Button that goes on to choose where to save the export.
export-choose = Exportar…
export-menu-export = Exportar…
export-menu-print = Imprimir…
# Format choice; the format name stays as it is.
export-format-webp = WebP (sin pérdida)
# Stands in for a format name in a sentence when the format is unknown.
export-format-unknown = imagen
# JPEG quality choices.
export-quality-low = Baja
export-quality-medium = Media
export-quality-high = Alta
export-quality-best = Máxima
# Size choices: the picture at its own size, or scaled up.
export-size-actual = Tamaño real
# $scale is how many times larger, such as 2.
export-size-scale = { $scale }×
# Under the size choices: the exported picture's size.
export-size-pixels = { $width } × { $height } píxeles
# $error is the system's reason.
export-dialog-failed = No se ha podido mostrar el diálogo de guardado: { $error }
# $path is where the file was saved.
export-done = Se ha exportado { $path }
export-failed = No se ha podido exportar: { $error }
# Shown if exporting ends unexpectedly.
export-stopped = la exportación se ha detenido

## Image window

# Shown when the user tries to edit (crop, rotate, adjust) an image that has markup.
image-marked-no-edit = Las imágenes con marcas no se pueden editar. Exporta para conservar las marcas, o elimínalas y cierra la barra de marcación.

# Shown if a background task ends unexpectedly.
image-loading-stopped = la carga se ha detenido
image-reverting-stopped = la restauración se ha detenido
image-rendering-stopped = la representación se ha detenido
image-saving-stopped = el guardado se ha detenido
image-markup-stopped = la marcación se ha detenido
image-no-version-store = No hay dónde guardar versiones
image-revert-failed = No se ha podido restaurar: { $error }
image-read-failed = No se ha podido leer { $path }: { $error }
image-keep-original-failed = No se ha podido conservar la versión original: { $error }
image-save-failed = No se ha podido guardar { $path }: { $error }
image-markup-start-failed = No se ha podido iniciar la marcación: { $error }
image-cannot-edit = Las animaciones y los dibujos SVG no se pueden editar.
image-cannot-mark-up = Las animaciones y los dibujos SVG no se pueden marcar.
image-mark-up-wait = Espera a que termine la edición y luego marca.
image-crop-needs-selection = Primero arrastra una selección (herramienta Seleccionar) y luego recorta.
image-size-needed = Introduce un ancho y un alto en píxeles.
# $name is a file name.
image-cannot-save-format = Los cambios en “{ $name }” no se pueden guardar en su formato. Usa Exportar ({ $keys }).
image-cannot-save-format-unbound = Los cambios en “{ $name }” no se pueden guardar en su formato. Usa Exportar.
image-cannot-export-animation = Las animaciones aún no se pueden exportar.
image-drop-pages = Las páginas se pueden soltar en un documento.
image-drag-failed = No se ha podido empezar a arrastrar.
image-picture-save-failed = No se ha podido guardar la imagen en tu carpeta Descargas.
image-open-failed = Apochromatic no puede abrir esta imagen
image-opening = Abriendo…
# Asked when an export's file name has another format's extension.
image-name-mismatch-title = El nombre no coincide con el formato
# $name is the file name, $format a format name such as PNG, $extension
# the name's extension without the dot.
image-name-mismatch = “{ $name }” se guardará como archivo { $format }, pero su nombre termina en .{ $extension }. Es posible que otras apps no lo abran.
image-name-mismatch-no-extension = “{ $name }” se guardará como archivo { $format }, pero su nombre no tiene extensión. Es posible que otras apps no lo abran.
image-choose-again = Elegir de nuevo
image-save-as-is = Guardar así
# Toolbar details, shown one after another: the image's size in pixels,
# the frame of an animation, the image's place among the window's, and
# whether it has unsaved edits.
image-dimensions = { $width } × { $height }
image-frame-position = fotograma { $current } de { $total }
image-position = { $current } de { $total }
image-edited = editada
# Toolbar tooltips.
image-sidebar = Barra lateral
image-zoom-out = Reducir
image-zoom-in = Ampliar
image-zoom = { $percent }%
image-fit = Ajustar a la ventana
image-actual-size = Tamaño real
image-undo = Deshacer
image-redo = Rehacer
image-rotate-left = Girar a la izquierda
image-rotate-right = Girar a la derecha
image-flip-horizontal = Voltear horizontalmente
image-flip-vertical = Voltear verticalmente
image-select = Selección rectangular
image-crop = Recortar a la selección
image-adjust-size-tool = Ajustar tamaño
image-adjust-color-tool = Ajustar color
# Tooltip and panel title.
image-inspector = Inspector
image-markup = Marcación
image-export = Exportar
image-settings = Ajustes
# Panel titles.
image-adjust-color = Ajustar color
image-adjust-size = Ajustar tamaño
# Adjust Color sliders.
image-exposure = Exposición
image-contrast = Contraste
image-saturation = Saturación
image-temperature = Temperatura
image-tint = Tinte
image-sepia = Sepia
image-sharpness = Nitidez
image-levels = Niveles
image-black-point = Punto negro
image-midtones = Medios tonos
image-white-point = Punto blanco
image-reset-all = Restablecer todo
# Adjust Size panel.
image-current-size = Tamaño actual: { $width } × { $height } píxeles
image-width = Ancho
image-height = Alto
image-scale-proportionally = Escalar proporcionalmente
# Button that applies the new size.
image-resize = Redimensionar
# Inspector panel.
image-inspector-loading = Cargando…
image-file = Archivo
image-format = Formato
image-dimensions-label = Dimensiones
image-pixels = { $width } × { $height } píxeles
# Which picture of a camera's RAW file is on screen: the label, and its two
# values. The preview is the JPEG that the camera stored in the file.
image-raw-shown = Imagen mostrada
image-raw-camera = Vista previa de la cámara
image-raw-developed = Revelada a partir del RAW
image-no-camera = No hay información de la cámara.
image-location = Ubicación
image-remove-location = Eliminar información de ubicación
image-no-location = No hay información de ubicación.
image-keywords-description = Palabras clave y descripción
image-keywords-hint = Palabras clave, separadas por comas
image-description = Descripción
image-keywords-unsupported = Las palabras clave se pueden guardar en archivos JPEG, PNG y WebP.
# Heading over the earlier versions of the file.
image-revert-to = Volver a
image-no-versions = No hay versiones anteriores.
image-revert = Restaurar
# A version's file size; $size is a number such as 512 or 1.5.
image-size-kb = { $size } KB
image-size-mb = { $size } MB
# Asked when closing a window whose markup was not exported. $count is
# how many images have such markup.
image-close-title = ¿Cerrar sin exportar las marcas?
image-close-body = { $count ->
    [one] Las marcas de una imagen solo duran mientras su ventana está abierta. Exporta la imagen para conservarlas: las marcas se dibujan en la copia que guardes.
   *[other] Las marcas de las imágenes solo duran mientras su ventana está abierta. Exporta cada imagen para conservarlas: las marcas se dibujan en la copia que guardes.
}
image-close-anyway = Cerrar de todos modos

## Markdown

markdown-read-failed = Apochromatic no puede leer este archivo
markdown-draw-failed = No se ha podido dibujar el documento
# Under the export's size choices.
markdown-export-size = El documento completo, { $width } × { $height } píxeles
# Search results.
markdown-not-found = No se ha encontrado
markdown-match = { $current } de { $total }
# Placeholder of the search field.
markdown-search = Buscar
# Toolbar tooltips.
markdown-smaller-text = Texto más pequeño
markdown-larger-text = Texto más grande
markdown-zoom = { $percent }%
markdown-actual-size = Tamaño real
markdown-limit-width = Limitar el ancho del texto
# Shows the Markdown's text beside the document, to edit it.
markdown-edit-source = Editar código fuente
# The bar over text selected in the document: inline code, and text with its styles taken off.
markdown-format-code = Código
markdown-format-plain = Texto sin formato
# The selection's link, its address and taking it off; then what the selected paragraphs become.
markdown-format-link = Enlace
markdown-format-link-address = Dirección del enlace
markdown-format-unlink = Quitar enlace
markdown-format-body = Texto normal
markdown-format-heading = Encabezado { $level }
markdown-format-bullets = Lista con viñetas
markdown-format-numbers = Lista numerada
markdown-format-tasks = Lista de tareas
markdown-format-quote = Cita
markdown-format-code-block = Bloque de código
markdown-format-rule = Línea horizontal
markdown-link-go = Ir
markdown-table-insert = Insertar tabla
markdown-table-row = Fila
markdown-table-row-above = Insertar fila encima
markdown-table-row-below = Insertar fila debajo
markdown-table-row-delete = Eliminar fila
markdown-table-column = Columna
markdown-table-column-left = Insertar columna a la izquierda
markdown-table-column-right = Insertar columna a la derecha
markdown-table-column-delete = Eliminar columna
markdown-table-align-left = Alinear a la izquierda
markdown-table-align-center = Centrar
markdown-table-align-right = Alinear a la derecha
markdown-table-delete = Eliminar tabla
markdown-image-insert = Insertar imagen
markdown-image-description = Descripción
markdown-image-edit = Editar imagen
markdown-image-replace = Elegir otra imagen
markdown-image-delete = Eliminar imagen
# Tooltip and panel title.
markdown-inspector = Inspector
markdown-export = Exportar
markdown-settings = Ajustes
# Inspector headings and labels.
markdown-file = Archivo
markdown-document = Documento
markdown-words = Palabras
markdown-lines = Líneas
markdown-pictures = Imágenes

## Spreadsheet window

sheet-rows = { $count ->
    [one] { $shown } fila
    [many] { $shown } de filas
   *[other] { $shown } filas
}
sheet-rows-estimate = unas { $shown } filas
sheet-selection-size = { $rows_text } × { $columns_text } seleccionadas
sheet-sum = Suma { $value }
sheet-average = Promedio { $value }
sheet-row-bubble = Fila { $row }
sheet-search = Buscar
sheet-searching = Buscando…
sheet-not-found = No se ha encontrado
sheet-match = { $current } de { $total }
sheet-match-more = { $current } de { $total }+
sheet-copy-too-much = Es más de lo que se puede copiar de una vez. Selecciona hasta { $limit } celdas.
sheet-copy-failed = No se ha podido copiar: { $error }
sheet-read-failed = Apochromatic no puede leer esta hoja de cálculo
sheet-changed = El archivo ha cambiado
sheet-changed-detail = Otro programa lo ha cambiado mientras estaba abierto. Vuelve a cargarlo para ver el contenido nuevo.
sheet-reload = Volver a cargar
sheet-go-to = Ir a celda o fila
sheet-smaller = Más pequeño
sheet-larger = Más grande
sheet-zoom = { $percent }%
sheet-actual-size = Tamaño real
sheet-open-as-text = Abrir como texto
sheet-settings = Ajustes
sheet-export-csv = Exportar como CSV…
sheet-exporting = Exportando { $percent }%
sheet-export-same-file = elige otro nombre; la hoja se lee de este archivo
sheet-export-too-long = una celda contiene más texto del que se puede escribir
sheet-cell-empty = Esta celda está vacía
sheet-cell-clipped = Solo se muestran los primeros { $count } caracteres. Al copiar se incluyen todos.
sheet-cell-value = Valor almacenado
sheet-cell-formula = Fórmula
sheet-chart = Esta hoja es un gráfico
sheet-chart-detail = Apochromatic muestra las celdas de un libro, no sus gráficos.
sheet-cut-off = Archivo dañado: no se pueden leer las filas siguientes
sheet-missing = No se muestra: { $list }
sheet-missing-charts = { $count ->
    [one] { $count } gráfico
   *[other] { $count } gráficos
}
sheet-missing-pictures = { $count ->
    [one] { $count } imagen
   *[other] { $count } imágenes
}
sheet-missing-shapes = { $count ->
    [one] { $count } forma
   *[other] { $count } formas
}
sheet-missing-comments = { $count ->
    [one] { $count } comentario
   *[other] { $count } comentarios
}
sheet-missing-conditional = formato condicional
sheet-missing-sparklines = minigráficos
sheet-missing-table-colors = colores de tabla
sheet-missing-sheets = { $count ->
    [one] { $count } hoja oculta
   *[other] { $count } hojas ocultas
}

## Text editor
# Text files open in the editor, and Markdown's source can be edited.
# Edits are saved a moment after the typing stops.

# The inspector heading over a text file's counts.
editor-text = Texto
# Where the cursor is, under the editor: line and column numbers.
editor-position = Lín. { $line }, col. { $column }
# Vim's modes, shown under the editor as vim shows them.
editor-vim-normal = NORMAL
editor-vim-insert = INSERTAR
editor-vim-visual = VISUAL
editor-vim-visual-line = LÍNEA VISUAL
# $command is what was typed after a colon.
editor-vim-unknown = No es una orden del editor: { $command }
editor-vim-not-found = No se ha encontrado: { $text }
editor-too-large = Este archivo es demasiado grande para abrirlo como texto.
editor-read-only = Solo lectura: una línea es demasiado larga para editarla
editor-changed-elsewhere = Otra app ha cambiado este archivo. Al guardar, tus cambios reemplazan el texto del archivo; el texto anterior se conserva en “Volver a”.
editor-save-failed = No se ha podido guardar el archivo: { $error }
editor-keep-failed = No se ha podido conservar la versión anterior del archivo: { $error }
# Shown if saving ends unexpectedly.
editor-saving-stopped = El guardado se ha detenido
editor-revert-to = Volver a
editor-no-versions-kept = Todavía no hay versiones anteriores. El archivo tal como estaba se conserva al guardar el primer cambio.
editor-revert = Restaurar
editor-no-versions = No hay dónde guardar versiones
editor-revert-failed = No se ha podido restaurar: { $error }
# Shown if reverting ends unexpectedly.
editor-reverting-stopped = La restauración se ha detenido

## Image details
# The camera's data in the image inspector: group headings, field names
# and the values Apochromatic words itself.

image-meta-camera = Cámara
image-meta-exposure = Exposición
image-meta-image = Imagen
image-meta-make = Marca
image-meta-model = Modelo
image-meta-lens = Objetivo
image-meta-exposure-time = Tiempo de exposición
# The lens aperture, written like f/2.8.
image-meta-f-number = Número f
image-meta-iso = ISO
image-meta-focal-length = Distancia focal
image-meta-exposure-bias = Compensación de exposición
image-meta-flash = Flash
image-meta-date-taken = Fecha de captura
image-meta-orientation = Orientación
image-meta-color-space = Espacio de color
image-meta-software = Software
image-meta-artist = Artista
image-meta-copyright = Derechos de autor
# $value is a number or fraction of seconds, such as 1/200.
image-meta-seconds = { $value } s
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
# How the camera was held; $value is the EXIF orientation, 1 to 8.
image-meta-orientation-value = { $value ->
    [1] Normal
    [2] Reflejada horizontalmente
    [3] Girada 180°
    [4] Reflejada verticalmente
    [5] Reflejada horizontalmente, girada 90° en sentido antihorario
    [6] Girada 90° en sentido horario
    [7] Reflejada horizontalmente, girada 90° en sentido horario
    [8] Girada 90° en sentido antihorario
   *[other] Desconocida ({ $value })
}
# $fired is yes or no; $mode is on (forced), off, auto or unknown;
# $redeye is yes when red-eye reduction was used.
image-meta-flash-value = { $fired ->
    [yes] Se disparó
   *[no] No se disparó
}{ $mode ->
    [on] , forzado
    [off] , desactivado
    [auto] , automático
   *[unknown] {""}
}{ $redeye ->
    [yes] , reducción de ojos rojos
   *[no] {""}
}
# $space names the color space; $code is its EXIF number, for other ones.
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Sin calibrar
   *[other] Otro ({ $code })
}

## Errors
# Reasons from Apochromatic's PDF, image and settings code. They are shown inside
# other messages, after a colon, such as "Could not save: { $error }", so
# they start in lower case. $detail is the underlying error, as MuPDF or
# the system gives it, often in English.

error-pdf-open = no se puede abrir el documento: { $detail }
error-pdf-page-out-of-range = la página { $page } no existe
error-pdf-password-protected = el documento está protegido con contraseña; ábrelo y copia sus páginas en su lugar
error-pdf-no-pages = no hay páginas que extraer
error-pdf-crop-outside = el área de recorte está fuera de la página
error-pdf-closed = documento cerrado
error-pdf-saved-unreadable = el documento guardado ya no se abre
error-image-read = no se puede leer el archivo: { $detail }
error-image-invalid = la imagen está dañada o no es válida: { $detail }
# $library is a program name, such as libheif.
error-image-missing-library = para abrir este formato hace falta { $library }, que no está instalado
# $format is an image format name, such as HEIC.
error-image-unsupported = las imágenes { $format } aún no son compatibles
error-image-encode = no se puede codificar la imagen: { $detail }
error-exif-malformed = los datos EXIF están mal formados
error-settings-read = no se pueden leer los ajustes: { $detail }
error-settings-invalid = ajustes no válidos: { $detail }
error-remove-location = no se ha podido eliminar la ubicación: { $error }
error-location-unsupported = la información de ubicación se puede eliminar de archivos JPEG, PNG, WebP y TIFF
error-xmp-unsupported = las palabras clave y las descripciones solo se pueden guardar en archivos JPEG, PNG y WebP

## Formats
# Image format names are the same in every language; this one has a word.

format-camera-raw = RAW de cámara

## The macOS menu bar, named as in macOS's own apps.
menu-about = Acerca de Apochromatic
menu-settings = Ajustes…
menu-services = Servicios
menu-hide = Ocultar Apochromatic
menu-hide-others = Ocultar otros
menu-show-all = Mostrar todo
menu-quit = Salir de Apochromatic
menu-file = Archivo
menu-open = Abrir…
menu-close = Cerrar ventana
menu-export = Exportar…
menu-print = Imprimir…
menu-edit = Edición
menu-undo = Deshacer
menu-redo = Rehacer
menu-cut = Cortar
menu-copy = Copiar
menu-paste = Pegar
menu-select-all = Seleccionar todo
menu-find = Buscar
menu-find-next = Buscar siguiente
menu-find-previous = Buscar anterior
menu-view = Visualización
menu-hide-sidebar = Ocultar barra lateral
menu-thumbnails = Miniaturas
menu-contents = Tabla de contenido
menu-notes = Resaltados y notas
menu-bookmarks = Marcadores
menu-zoom-in = Ampliar
menu-zoom-out = Reducir
menu-actual-size = Tamaño real
menu-zoom-to-fit = Ajustar a la ventana
menu-inspector = Mostrar inspector
menu-slideshow = Pase de diapositivas
menu-full-screen = Entrar en pantalla completa
menu-exit-full-screen = Salir de pantalla completa
menu-go = Ir
menu-next-page = Página siguiente
menu-previous-page = Página anterior
menu-go-to-page = Ir a la página…
menu-bookmark = Añadir marcador
menu-tools = Herramientas
menu-markup = Mostrar barra de herramientas de marcación
menu-rotate-left = Girar a la izquierda
menu-rotate-right = Girar a la derecha
menu-crop = Recortar
menu-adjust-color = Ajustar color…
menu-window = Ventana
menu-minimize = Minimizar
menu-zoom = Zoom
menu-bring-all-to-front = Traer todo al frente

settings-tab-general = General
settings-tray = Seguir en el área de notificación al cerrar la última ventana
settings-tray-note = Su icono, junto al reloj de la barra de tareas, abre una ventana o cierra la aplicación. Solo aparece cuando no hay ninguna ventana abierta.
tray-open = Abrir Apochromatic
