# Apochromatic's interface text in Hungarian (Magyar), translated from i18n/en/Apochromatic.ftl.
#
# A first draft, open to further review. Keys, section headings and `{ $name }` values
# stay as in English; only the text after `=` is translated.
#
# Terms used throughout: markup = jelölés, note = jegyzet, highlight = kiemelés,
# annotation = annotáció, redact/redaction = kitakarás, inspector = felügyelő,
# zoom in/out = nagyítás/kicsinyítés, bookmark = könyvjelző, page = oldal.
# redaction mark = kitakarás (not jelölés), export = exportálás, crop = körülvágás.
# Buttons and menu items use the action noun (Mentés, Mégse, Bezárás); the user
# is addressed formally (Ön). Suffixes are kept off `{ $name }` values.

## Language

language-name = Magyar

## Common

common-cancel = Mégse
common-close = Bezárás
common-save = Mentés

## Settings

settings-title = Beállítások
settings-appearance = Megjelenés
settings-windows = Ablakok
settings-default-app = Alapértelmezett alkalmazás
settings-default-app-note = Az Apochromatic legyen az az alkalmazás, amely a PDF-eket, képeket, SVG-rajzokat és Markdown-fájlokat megnyitja.
settings-default-app-note-windows = A Windowsban az alapértelmezett alkalmazások csak a rendszer saját Beállítások alkalmazásában választhatók ki. Ez ott megnyitja az Apochromatic oldalát.
settings-default-app-note-macos = A macOS minden típushoz megerősítést kér: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP és AVIF.
settings-default-app-status = { $total } fájltípusból { $set } nyílik meg az Apochromatickal.
settings-default-app-button = Beállítás alapértelmezettként
settings-default-app-button-windows = Beállítások megnyitása
settings-default-app-no-entry = Az Apochromatic asztali bejegyzése (desktop entry) nincs telepítve, így a rendszer nem tud vele fájlokat megnyitni. Telepítse az Apochromaticot csomagból vagy a scripts/install.sh segítségével.
settings-default-app-no-bundle = Ahhoz, hogy az Apochromatic alapértelmezett legyen, az Apochromatic.app-ból indítsa el.
settings-default-app-failed = Nem sikerült az Apochromaticot alapértelmezetté tenni: { $error }
settings-storage = Tárolás
settings-version = Apochromatic { $version } ({ $build })
settings-version-development = Apochromatic { $version } (fejlesztői változat, { $build })

## Markup toolbar

markup-tool-select = Kijelölés
markup-tool-area = Téglalap alakú kijelölés
markup-tool-sketch = Vázlat
markup-tool-draw = Rajzolás
markup-tool-mark = Jelölés
markup-tool-notation = Szabadkézi
markup-pdf-text = PDF-szöveg
markup-notation-help = Előbb jelöljön ki szöveget, vagy húzza a mutatót az oldalon.
markup-notation-drag = Jelölés hozzáadásához húzza a mutatót a képen.
markup-notation-bracket = Szögletes zárójelek
markup-notation-crossed-off = Áthúzás X-szel
markup-notation-circle = Kör
markup-notation-box = Keret
markup-tool-shapes = Alakzatok
markup-tool-text-box = Szövegdoboz
markup-tool-note = Megjegyzés
markup-comments-help = Kattintson a rögzítéshez, húzással jelöljön ki területet, vagy előbb jelöljön ki szöveget.
markup-comments-place = Hová kerüljenek a megjegyzések?
markup-comments-local = Helyi fájl
markup-comments-local-help = A PDF nem változik. Itt nyissa meg újra.
markup-comments-pdf = A PDF-be
markup-comments-pdf-help = Akinél megvan a PDF, az olvashatja őket.
markup-review-failed = A helyi megjegyzések nem használhatók. { $error }
markup-finish-comment = Előbb mentse a megjegyzést, vagy szakítsa meg a szerkesztését.
markup-comment-saving = A megjegyzés mentése még tart. Közben tovább olvashat. A szerkesztés a mentés után folytatható.
pdf-close-unsaved = Bezárja a módosítások mentése nélkül?
markup-copy-combined = PDF-jelölések és helyi megjegyzések másolása
markup-copy-pending = A jelölések megváltoztak. Próbálja meg újra a másolást egy pillanat múlva.
markup-review-unsaved = A PDF mentése sikerült, de a megjegyzésfájl frissítése nem. Bezárás előtt próbálja újra, hogy a helyi megjegyzései továbbra is elérhetők legyenek.
markup-retry = Újra
pages-local-copy = Az oldalak másolása sikerült. A helyi megjegyzések az eredeti PDF-hez tartoznak továbbra is.
markup-copy-marks = Jelölések másolása
markup-marks-copied = { $count } jelölés másolva
markup-no-marks = Nincs másolható jelölés
markup-marks-failed = A jelölések nem olvashatók
pages-redact-marking = A kijelölt szöveg megjelölése még folyamatban van. Próbálja újra egy pillanat múlva.
markup-tool-sign = Aláírás
markup-tool-redact = Kitakarás
markup-apply = Alkalmaz
markup-apply-redactions = Kitakarások alkalmazása
markup-shape-style = Alakzatstílus
markup-border-color = Szegély színe
markup-fill-color = Kitöltés színe
markup-text-style = Szövegstílus
markup-text-bold = Félkövér
markup-text-italic = Dőlt
markup-text-box-color = A doboz színe
markup-delete = Törlés
markup-undo = Visszavonás
markup-redo = Ismétlés

## Markup menus

markup-shape-rectangle = Téglalap
markup-shape-rounded-rectangle = Lekerekített téglalap
markup-shape-oval = Ellipszis
markup-shape-line = Vonal
markup-shape-arrow = Nyíl
markup-shape-star = Csillag
markup-shape-polygon = Sokszög
markup-shape-speech-bubble = Szövegbuborék
markup-shape-loupe = Nagyító
markup-shape-mask = Maszk
markup-style-highlight = Kiemelés
markup-style-underline = Aláhúzás
markup-style-strikethrough = Áthúzás
markup-style-squiggly = Hullámos aláhúzás
markup-menu-color = Szín
markup-menu-font = Betűtípus
markup-menu-size = Méret
markup-menu-alignment = Igazítás
markup-line-width = { $width } pt
markup-dashed = Szaggatott

## Notes

markup-kind-note = Jegyzet
markup-kind-text-box = Szövegdoboz
markup-kind-stamp = Bélyegző
markup-kind-redaction = Kitakarás
markup-kind-shape = Alakzat
markup-note-delete = Jegyzet törlése
markup-note-done = Kész
markup-note-placeholder = Megjegyzés hozzáadása…
markup-notes-empty = Nincsenek kiemelések vagy jegyzetek
markup-notes-empty-hint = A kiemelések, jegyzetek és szövegdobozok itt jelennek meg.
markup-notes-page = { $page }. oldal

## Markup errors

markup-change-failed = Nem sikerült módosítani a dokumentumot: { $error }
markup-copy-area-failed = Nem sikerült másolni a területet: { $error }
markup-document-closed = a dokumentum bezárult
markup-render-area-failed = nem sikerült megjeleníteni a területet
markup-copy-stopped = a másolás leállt

## Signatures

signature-menu-empty = Még nincsenek aláírások.
signature-delete = Aláírás törlése
signature-create = Aláírás létrehozása…
signature-dialog-title = Aláírás létrehozása
signature-tab-draw = Rajzolás
signature-tab-type = Gépelés
signature-tab-image = Kép
signature-draw-hint = Írjon alá a vonalon egérrel, tollal vagy érintőpaddal.
signature-your-name = Az Ön neve
signature-image-hint = Válasszon fényképet vagy szkennelt képet a fehér papírra írt aláírásáról.
signature-choose-image = Kép kiválasztása…
signature-description = Leírás, például Teljes név vagy Monogram
signature-clear = Ürítés
signature-ink = Tinta
signature-thickness = Vastagság
signature-sign-first = Előbb írjon alá, aztán mentsen.
signature-default-name = Aláírás { $number }
signature-change-failed = Nem sikerült módosítani az aláírásokat: { $error }
signature-no-data-folder = nincs adatmappa: a HOME nincs beállítva
signature-removing-stopped = az eltávolítás leállt
signature-saving-stopped = a mentés leállt
signature-reading-stopped = az olvasás leállt
signature-not-an-image = a fájl nem olyan kép, amelyet az Apochromatic be tud olvasni
signature-no-frames = a képnek nincsenek képkockái
signature-not-found = a képen nem található aláírás

## Dragging

drag-pages-need-document = Oldalakat csak dokumentumra lehet ejteni.
drag-image-unsupported = Az Apochromatic nem tudja megnyitni ezt a képet.
drag-area-failed = Nem sikerült áthúzni a területet: { $error }
drag-pages-failed = Nem sikerült áthúzni az oldalakat: { $error }
drag-start-failed = Nem sikerült elkezdeni a húzást.
drag-file-pages = Oldalak
drag-file-one-page = { $name } ({ $page }. oldal)
drag-file-page-range = { $name } ({ $first }–{ $last }. oldal)
drag-file-image = Kép
drop-pdf-title = Hozzáadja ehhez a dokumentumhoz?
drop-pdf-body = „{ $name }”: hozzáfűzi ennek a dokumentumnak a végéhez, vagy saját ablakban nyitja meg?
drop-pdfs-body = { $count ->
    [one] { $count } PDF-fájl: hozzáfűzi ennek a dokumentumnak a végéhez, vagy saját ablakban nyitja meg?
   *[other] { $count } PDF-fájl: hozzáfűzi őket ennek a dokumentumnak a végéhez, vagy mindegyiket saját ablakban nyitja meg?
}
drop-pdf-add = Hozzáfűzés a végéhez
drop-pdf-open = Megnyitás külön

## PDF window

pdf-opening = Megnyitás…
pdf-open-failed = Az Apochromatic nem tudja megnyitni ezt a dokumentumot
pdf-no-pages = A dokumentumnak nincsenek oldalai.
pdf-document-closed = a dokumentum bezárult
pdf-keep-original-failed = nem sikerült megtartani az eredeti változatot: { $error }
pdf-save-failed = Nem sikerült menteni: { $error }
pdf-nothing-to-paste = Nincs mit beilleszteni.
pdf-pasting-stopped = a beillesztés leállt
pdf-file-dialog-failed = Nem sikerült megjeleníteni a fájlválasztó ablakot: { $error }
pdf-bookmarks-no-home = A könyvjelzők nem menthetők: a HOME nincs beállítva
pdf-bookmarks-save-failed = Nem sikerült menteni a könyvjelzőket: { $error }
pdf-bookmark-page = { $page }. oldal

pdf-password-protected = Ez a fájl jelszóval védett: „{ $name }”
pdf-password = Jelszó
pdf-password-wrong = Helytelen jelszó. Próbálja újra.
pdf-unlock = Feloldás

pdf-sidebar = Oldalsáv
pdf-page-of = / { $count }
pdf-zoom-out = Kicsinyítés
pdf-zoom-in = Nagyítás
pdf-zoom-percent = { $percent }%
pdf-fit-page = Oldalhoz igazítás
pdf-fit-width = Szélességhez igazítás
pdf-actual-size = Tényleges méret
pdf-view-continuous = Folyamatos görgetés
pdf-view-single-page = Egy oldal
pdf-view-two-pages = Két oldal
pdf-undo = Visszavonás
pdf-redo = Ismétlés
pdf-rotate-left = Forgatás balra
pdf-rotate-right = Forgatás jobbra
pdf-inspector = Felügyelő
pdf-markup = Jelölés
pdf-export = Exportálás
pdf-settings = Beállítások

pdf-search = Keresés
pdf-search-not-found = Nincs találat
pdf-searching = Keresés…
pdf-search-match = { $current } / { $total }
pdf-search-match-more = { $current } / { $total }+

pdf-inspector-file = Fájl
pdf-inspector-document = Dokumentum
pdf-inspector-title = Cím
pdf-inspector-author = Szerző
pdf-inspector-subject = Tárgy
pdf-inspector-keywords = Kulcsszavak
pdf-inspector-created = Létrehozva
pdf-inspector-modified = Módosítva
pdf-inspector-application = Alkalmazás
pdf-inspector-producer = PDF-előállító
pdf-inspector-version = Verzió
pdf-inspector-security = Biztonság
pdf-inspector-not-encrypted = Nincs titkosítva
pdf-inspector-encrypted = Titkosítva ({ $method })
pdf-inspector-page-count = { $count ->
    [one] { $count } oldal
   *[other] { $count } oldal
}
pdf-inspector-page-size = Oldalméret
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } hüvelyk)
pdf-loading = Betöltés…

pdf-tab-pages = Oldalak
pdf-tab-contents = Tartalom
pdf-tab-notes = Kiemelések és jegyzetek
pdf-tab-bookmarks = Könyvjelzők
pdf-no-outline = Nincs tartalomjegyzék
pdf-no-outline-detail = Ez a dokumentum nem tartalmaz tartalomjegyzéket.
pdf-no-bookmarks = Nincsenek könyvjelzők
pdf-no-bookmarks-detail = Könyvjelző hozzáadása egy oldalhoz: { $keys }
pdf-no-bookmarks-detail-unbound = A könyvjelzővel ellátott oldalak itt jelennek meg.
pdf-remove-bookmark = Könyvjelző eltávolítása

## Page editing

pages-menu = Oldalak
pages-insert-blank = Üres oldal beszúrása
pages-insert-file = Beszúrás fájlból…
pages-copy = { $count ->
    [one] Oldal másolása
   *[other] Oldalak másolása
}
pages-paste = { $count ->
    [one] Oldal beillesztése
   *[other] { $count } oldal beillesztése
}
pages-crop = Körülvágás a kijelölésre
pages-select-all = Összes oldal kijelölése
pages-delete = { $count ->
    [one] Oldal törlése
   *[other] Oldalak törlése
}
pages-apply-redactions = Kitakarások alkalmazása…
pages-no-copied = Nincsenek beilleszthető másolt oldalak.
pages-copied = { $count ->
    [one] { $count } oldal másolva.
   *[other] { $count } oldal másolva.
}
pages-copy-failed = Nem sikerült másolni az oldalakat: { $error }
pages-reading-stopped = az olvasás leállt
pages-image-unreadable = nem olyan kép, amelyet az Apochromatic be tud olvasni
pages-read-failed = Nem sikerült beolvasni a fájlt: { $error }
pages-at-least-one = A dokumentumnak legalább egy oldalt tartalmaznia kell.
pages-crop-needs-area = Előbb jelöljön ki egy területet a téglalap alakú kijelölés eszközzel.
pages-change-failed = Nem sikerült módosítani az oldalakat: { $error }
pages-no-redactions = Nem volt alkalmazandó kitakarás.
pages-redactions-applied = { $count ->
    [one] { $count } kitakarás alkalmazva.
   *[other] { $count } kitakarás alkalmazva.
}
pages-forget-versions-failed = Nem sikerült törölni a korábbi változatokat: { $error }
pages-redact-title = Alkalmazza a kitakarásokat?
pages-redact-body = { $count ->
    [one] A kitakarás alatti szöveg, képek és rajzok véglegesen törlődnek a dokumentumból, a kitakarás pedig fekete téglalappá válik. Ez nem vonható vissza, és a fájl Apochromatic által megőrzött korábbi változatai is törlődnek.
   *[other] A kitakarások alatti szöveg, képek és rajzok ({ $count } helyen) véglegesen törlődnek a dokumentumból, a kitakarások pedig fekete téglalapokká válnak. Ez nem vonható vissza, és a fájl Apochromatic által megőrzött korábbi változatai is törlődnek.
}
pages-redact-apply = Alkalmaz

## PDF export

pages-export-title = Exportálás
pages-export-format = Formátum
pages-export-reduce = Fájlméret csökkentése (képek 150 dpi felbontással)
pages-export-flatten = Annotációk és űrlapmezők véglegesítése
pages-export-flatten-detail = A jelölések és a kitöltött mezők az oldalak részévé válnak, és többé nem szerkeszthetők. A még nem alkalmazott kitakarások kimaradnak.
pages-export-encrypt = Titkosítás jelszóval
pages-export-password = Jelszó
pages-export-verify-password = Jelszó megerősítése
pages-export-resolution = Felbontás
pages-export-dpi = { $dpi } dpi
pages-export-quality = Minőség
pages-export-quality-low = Alacsony
pages-export-quality-medium = Közepes
pages-export-quality-high = Magas
pages-export-quality-best = Legjobb
pages-export-one-file = Minden oldal egy fájlba kerül.
pages-export-file-per-page = Minden oldal külön fájlba kerül, a választott név után számozva.
pages-export-selected-only = { $count ->
    [one] Csak a kijelölt oldal
   *[other] Csak a kijelölt { $count } oldal
}
pages-export-choose = Exportálás…
pages-export-no-password = Adjon meg egy jelszót.
pages-export-password-mismatch = A jelszavak nem egyeznek.
pages-export-file-name = { $name } (exportált)
pages-export-untitled = dokumentum
pages-export-same-file = Exportáljon új fájlba; ez a dokumentum magától menti magát.
pages-export-exporting = Exportálás: „{ $name }”…
pages-export-done = Exportálva: „{ $name }”.
pages-export-done-images = { $count } kép exportálva.
pages-export-failed = Nem sikerült exportálni: { $error }
pages-export-stopped = az exportálás leállt

## Start window

app-start-hint = Nyisson meg egy fájlt, vagy húzza ide.
app-start-open = Fájl megnyitása
app-start-practice = Jelölés kipróbálása
app-start-practice-tip = Gyakoroljon egy minta PDF-fájlon
app-title-dev = { $title } (fejlesztői)
app-viewer-missing = { $kind }: ez a megjelenítő még nem készült el.
app-cannot-open = Az Apochromatic nem tudja megnyitni ezt a fájltípust.
app-cannot-read = Az Apochromatic nem tudja beolvasni ezt a fájlt: { $error }
app-kind-pdf = PDF-dokumentum
app-kind-image = { $format }-kép
app-kind-svg = SVG-rajz
app-kind-markdown = Markdown-dokumentum
app-kind-text = Szövegfájl
app-file-dialog-failed = Nem sikerült megjeleníteni a fájlválasztó ablakot: { $error }

## Actions

action-open = Megnyitás
action-settings = Beállítások

## Toolbar

app-toolbar-keep-shown = Az eszköztár mindig látható
app-toolbar-auto-hide = Az eszköztár elrejtése, amikor a mutató elhagyja az ablakot
app-toolbar-more = Továbbiak

## File facts

app-fact-folder = Mappa
app-fact-modified = Módosítva
app-size-bytes = { $count } bájt
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-invalid = Érvénytelen hivatkozás ({ $uri }): { $error }
app-link-open-failed = Nem sikerült megnyitni a hivatkozást ({ $uri }): { $error }
app-paste-needs-wl-clipboard = képek beillesztéséhez telepítse a wl-clipboard csomagot
app-copy-needs-wl-clipboard = képek másolásához telepítse a wl-clipboard csomagot
app-copy-no-pixels = a területen nincsenek képpontok
app-copy-no-input = a wl-copy nem kapott bemenetet
app-copy-failed = a wl-copy hibát jelzett
app-clipboard-open-failed = Nem sikerült megnyitni a vágólapot: { $error }
app-copy-image-failed = Nem sikerült másolni a képet: { $error }

## Printing

print-failed = Nem sikerült nyomtatni: { $error }
print-stopped = A nyomtatás leállt
print-unavailable = A nyomtatás ezen a rendszeren még nem érhető el.
print-no-window = Nem sikerült nyomtatni: nincs ablak, amely fölött a nyomtatási párbeszédpanel megjelenhetne
print-dialog-failed = Nem sikerült megjeleníteni a nyomtatási párbeszédpanelt: { $error }
print-job-not-started = a nyomtató nem indította el a feladatot
print-printer-stopped = a nyomtató leállt
print-no-dialog = A nyomtatáshoz az asztali környezet nyomtatási párbeszédablaka kell, amely egy XDG asztali portállal érkezik, például az xdg-desktop-portal-gtk csomaggal.
print-no-cups = Csak fájlba nyomtatás működik: a nyomtatókhoz CUPS kell, amely nincs telepítve.
print-cups-stopped = Csak fájlba nyomtatás működik, amíg a CUPS nyomtatási szolgáltatás nem fut.
print-no-printer = Nincs beállított nyomtató, így csak fájlba nyomtatás működik. Adjon hozzá egyet a nyomtatóbeállításokban vagy a localhost:631 címen.
print-not-set-up = A(z) { $printer } nyomtató megtalálható a hálózaton, de nincs beállítva, így a nyomtatási párbeszédablak talán nem éri el. Adja hozzá a nyomtatóbeállításokban vagy a localhost:631 címen.

## File dialogs

dialog-open = Megnyitás
dialog-filter-all = Minden támogatott fájl
dialog-filter-pdf = PDF-dokumentumok
dialog-filter-images = Képek
dialog-filter-svg = SVG-rajzok
dialog-filter-markdown = Markdown-fájlok
dialog-filter-text = Szövegfájlok
dialog-choose-signatures = Válassza ki az aláírások mappáját
dialog-choose-versions = Válassza ki a verzióelőzmények mappáját
dialog-choose-bookmarks = Válassza ki a könyvjelzőfájlt
dialog-choose-picture = Válasszon képet

## Command line

usage-help =
    Használat: Apochromatic [FILE]...

    Megjelenítő mindenféle fájlhoz. A fájlok a futó Apochromatic ablakaiban
    nyílnak meg; az Apochromatic szükség esetén elindul.

    Kapcsolók:
      -h, --help     A súgó megjelenítése
      -V, --version  A verzió megjelenítése


## Settings, continued

settings-language = Nyelv
settings-language-system = Rendszer alapértelmezése: { $language }
settings-input-language = Beviteli nyelv
settings-input-language-system = A billentyűzetkiosztás szerint
settings-input-language-note = Meghatározza, melyik oldalon kezdődik egy üres szövegmező. A begépelt szöveg megtartja a saját irányát.
settings-text-editor = Szövegszerkesztő
settings-editor-font-system = Rendszer fix szélességű betűtípusa
settings-vim = Vim-mozgások
settings-vim-note = Szerkesztés a Vim módjaival és parancsaival: Esc a normál módhoz, i a gépeléshez, :w a mentéshez.

settings-appearance-system = Rendszer
settings-appearance-light = Világos
settings-appearance-dark = Sötét
settings-document-font = Markdown
settings-document-font-note = A Markdown-dokumentumok szövege.
settings-document-font-default = Alapértelmezett
settings-raw-font = Nyers szöveg
settings-raw-font-note = Kódblokkok, szövegközi kód, szövegfájlok és a Markdown-forrás. Csak fix szélességű betűtípusok jelennek meg.
settings-system-accent = A rendszer kiemelőszínének használata
settings-omarchy-note = A színek az Omarchy-téma („{ $theme }”) kiemelőszínéből készülnek.
settings-system-accent-note = A színek a rendszer kiemelőszínéből készülnek.
settings-system-accent-none = A rendszernek nincs kiemelőszíne, ezért az Apochromatic az alább kiválasztott színt használja.
settings-accent-chosen-note = A színek az alább kiválasztott színből készülnek.
settings-auto-hide = Az eszköztár elrejtése, amikor a mutató elhagyja az ablakot
settings-auto-hide-note = Az eszköztár a dokumentum fölött lebeg, és eltűnik, amíg a mutató az ablakon kívül van.
settings-animations = Animációk
settings-animations-note = A dokumentumok görgetéskor és nagyításkor siklanak.
settings-animations-reduced = Kikapcsolva, amíg a rendszer csökkentett mozgást kér.
settings-corner-radius = Sarkok lekerekítése
settings-corner-radius-note = A párbeszédpanelekhez.
settings-corner-radius-value = { $radius } px
settings-storage-signatures = Aláírások mappája
settings-storage-versions = Verzióelőzmények mappája
settings-storage-bookmarks = Könyvjelzőfájl
settings-storage-apply = Alkalmaz
settings-storage-choose = Tallózás…
settings-storage-note = A régi helyen tárolt fájlok ott maradnak; helyezze át őket, ha továbbra is használni szeretné őket. Az Apochromatic alkalmazás beállításainak helye: { $file }.
settings-save-failed = Nem sikerült menteni a beállításokat: { $error }
settings-no-location = Nincs hely a beállítások számára: a HOME nincs beállítva
settings-full-path = Teljes elérési utat adjon meg, például ~/Documents/Apochromatic.
settings-path-is-folder = Ez mappa, nem fájl: { $path }
settings-folder-missing = Nincs ilyen mappa: { $path }. Előbb hozza létre, vagy válasszon egy másikat.
settings-path-is-file = Ez fájl, nem mappa: { $path }
settings-cannot-write = Az Apochromatic nem tud írni ide: { $path } – { $error }.

## Export dialog

export-title = Exportálás
export-format = Formátum
export-quality = Minőség
export-size = Méret
export-choose = Exportálás…
export-menu-export = Exportálás…
export-menu-print = Nyomtatás…
export-format-webp = WebP (veszteségmentes)
export-format-unknown = kép
export-quality-low = Alacsony
export-quality-medium = Közepes
export-quality-high = Magas
export-quality-best = Legjobb
export-size-actual = Tényleges méret
export-size-scale = { $scale }×
export-size-pixels = { $width } × { $height } képpont
export-dialog-failed = Nem sikerült megjeleníteni a mentési párbeszédpanelt: { $error }
export-done = Exportálva: { $path }
export-failed = Nem sikerült exportálni: { $error }
export-stopped = az exportálás leállt

## Image window

image-marked-no-edit = A jelöléseket tartalmazó képek nem szerkeszthetők. A jelölések megtartásához exportálja a képet, vagy törölje a jelöléseket, és zárja be a Jelölés eszközsort.

image-loading-stopped = a betöltés leállt
image-reverting-stopped = a visszaállítás leállt
image-rendering-stopped = a megjelenítés leállt
image-saving-stopped = a mentés leállt
image-markup-stopped = a jelölés leállt
image-no-version-store = Nincs hely a változatok tárolására
image-revert-failed = Nem sikerült visszaállítani: { $error }
image-read-failed = Nem sikerült beolvasni a fájlt ({ $path }): { $error }
image-keep-original-failed = Nem sikerült megtartani az eredeti változatot: { $error }
image-save-failed = Nem sikerült menteni a fájlt ({ $path }): { $error }
image-markup-start-failed = Nem sikerült elindítani a jelölést: { $error }
image-cannot-edit = Animációk és SVG-rajzok nem szerkeszthetők.
image-cannot-mark-up = Animációkra és SVG-rajzokra nem lehet jelölést tenni.
image-mark-up-wait = Várja meg, amíg a szerkesztés befejeződik, majd jelöljön.
image-crop-needs-selection = Előbb húzzon ki egy kijelölést (Kijelölés eszköz), aztán vágja körül.
image-size-needed = Adja meg a szélességet és a magasságot képpontban.
image-cannot-save-format = „{ $name }”: a módosítások nem menthetők a fájl formátumában. Használja az Exportálást ({ $keys }).
image-cannot-save-format-unbound = „{ $name }”: a módosítások nem menthetők a fájl formátumában. Használja az Exportálást.
image-cannot-export-animation = Animációk még nem exportálhatók.
image-drop-pages = Oldalakat csak dokumentumra lehet ejteni.
image-drag-failed = Nem sikerült elkezdeni a húzást.
image-picture-save-failed = Nem sikerült menteni a képet a Letöltések mappába.
image-open-failed = Az Apochromatic nem tudja megnyitni ezt a képet
image-opening = Megnyitás…
image-name-mismatch-title = A név nem egyezik a formátummal
image-name-mismatch = A fájl („{ $name }”) { $format } formátumban lesz mentve, de a neve .{ $extension } végződésű. Előfordulhat, hogy más alkalmazások nem tudják megnyitni.
image-name-mismatch-no-extension = A fájl („{ $name }”) { $format } formátumban lesz mentve, de a nevének nincs kiterjesztése. Előfordulhat, hogy más alkalmazások nem tudják megnyitni.
image-choose-again = Újraválasztás
image-save-as-is = Mentés így
image-dimensions = { $width } × { $height }
image-frame-position = képkocka: { $current } / { $total }
image-position = { $current } / { $total }
image-edited = szerkesztve
image-sidebar = Oldalsáv
image-zoom-out = Kicsinyítés
image-zoom-in = Nagyítás
image-zoom = { $percent }%
image-fit = Ablakhoz igazítás
image-actual-size = Tényleges méret
image-undo = Visszavonás
image-redo = Ismétlés
image-rotate-left = Forgatás balra
image-rotate-right = Forgatás jobbra
image-flip-horizontal = Vízszintes tükrözés
image-flip-vertical = Függőleges tükrözés
image-select = Téglalap alakú kijelölés
image-crop = Körülvágás a kijelölésre
image-adjust-size-tool = Méret módosítása
image-adjust-color-tool = Színek módosítása
image-inspector = Felügyelő
image-markup = Jelölés
image-export = Exportálás
image-settings = Beállítások
image-adjust-color = Színek módosítása
image-adjust-size = Méret módosítása
image-exposure = Expozíció
image-contrast = Kontraszt
image-saturation = Telítettség
image-temperature = Színhőmérséklet
image-tint = Színárnyalat
image-sepia = Szépia
image-sharpness = Élesség
image-levels = Szintek
image-black-point = Fekete pont
image-midtones = Középtónusok
image-white-point = Fehér pont
image-reset-all = Összes visszaállítása
image-current-size = Jelenlegi méret: { $width } × { $height } képpont
image-width = Szélesség
image-height = Magasság
image-scale-proportionally = Arányos méretezés
image-resize = Átméretezés
image-inspector-loading = Betöltés…
image-file = Fájl
image-format = Formátum
image-dimensions-label = Méretek
image-pixels = { $width } × { $height } képpont
# Which picture of a camera's RAW file is on screen: the label, and its two
# values. The preview is the JPEG that the camera stored in the file.
image-raw-shown = Megjelenített kép
image-raw-camera = A fényképezőgép előnézete
image-raw-developed = RAW-ból előhívva
image-no-camera = Nincsenek fényképezőgép-adatok.
image-location = Hely
image-remove-location = Helyadatok eltávolítása
image-no-location = Nincsenek helyadatok.
image-keywords-description = Kulcsszavak és leírás
image-keywords-hint = Kulcsszavak, vesszővel elválasztva
image-description = Leírás
image-keywords-unsupported = Kulcsszavak JPEG-, PNG- és WebP-fájlokba menthetők.
image-revert-to = Visszaállítás korábbi változatra
image-no-versions = Nincsenek korábbi változatok.
image-revert = Visszaállítás
image-size-kb = { $size } KB
image-size-mb = { $size } MB
image-close-title = Bezárja a jelölések exportálása nélkül?
image-close-body = { $count ->
    [one] A képen lévő jelölések csak addig maradnak meg, amíg az ablaka nyitva van. Megtartásukhoz exportálja a képet: a jelölések a mentett másolatba kerülnek.
   *[other] A képeken lévő jelölések csak addig maradnak meg, amíg az ablakuk nyitva van. Megtartásukhoz exportálja az egyes képeket: a jelölések a mentett másolatba kerülnek.
}
image-close-anyway = Bezárás mindenképp

## Markdown

markdown-read-failed = Az Apochromatic nem tudja beolvasni ezt a fájlt
markdown-draw-failed = Nem sikerült megjeleníteni a dokumentumot
markdown-export-size = A teljes dokumentum, { $width } × { $height } képpont
markdown-not-found = Nincs találat
markdown-match = { $current } / { $total }
markdown-search = Keresés
markdown-smaller-text = Kisebb szöveg
markdown-larger-text = Nagyobb szöveg
markdown-zoom = { $percent }%
markdown-actual-size = Tényleges méret
markdown-limit-width = Szövegszélesség korlátozása
markdown-edit-source = Forrás szerkesztése
# The bar over text selected in the document: inline code, and text with its styles taken off.
markdown-format-code = Kód
markdown-format-plain = Egyszerű szöveg
# The selection's link, its address and taking it off; then what the selected paragraphs become.
markdown-format-link = Hivatkozás
markdown-format-link-address = Hivatkozás címe
markdown-format-unlink = Hivatkozás eltávolítása
markdown-format-body = Szövegtörzs
markdown-format-heading = { $level }. címsor
markdown-format-bullets = Felsorolás
markdown-format-numbers = Számozott lista
markdown-format-tasks = Feladatlista
markdown-format-quote = Idézet
markdown-format-code-block = Kódblokk
markdown-format-rule = Vízszintes vonal
markdown-link-go = Ugrás
markdown-table-insert = Táblázat beszúrása
markdown-table-row = Sor
markdown-table-row-above = Sor beszúrása fölé
markdown-table-row-below = Sor beszúrása alá
markdown-table-row-delete = Sor törlése
markdown-table-column = Oszlop
markdown-table-column-left = Oszlop beszúrása balra
markdown-table-column-right = Oszlop beszúrása jobbra
markdown-table-column-delete = Oszlop törlése
markdown-table-align-left = Balra igazítás
markdown-table-align-center = Középre igazítás
markdown-table-align-right = Jobbra igazítás
markdown-table-delete = Táblázat törlése
markdown-image-insert = Kép beszúrása
markdown-image-description = Leírás
markdown-image-edit = Kép szerkesztése
markdown-image-replace = Másik kép választása
markdown-image-delete = Kép törlése
markdown-inspector = Felügyelő
markdown-export = Exportálás
markdown-settings = Beállítások
markdown-file = Fájl
markdown-document = Dokumentum
markdown-words = Szavak
markdown-lines = Sorok
markdown-pictures = Képek

## Spreadsheet window

sheet-rows =
    { $count ->
        [one] { $shown } sor
       *[other] { $shown } sor
    }
sheet-rows-estimate = kb. { $shown } sor
sheet-selection-size = { $rows_text } × { $columns_text } kijelölve
sheet-sum = Összeg: { $value }
sheet-average = Átlag: { $value }
sheet-row-bubble = { $row }. sor
sheet-search = Keresés
sheet-searching = Keresés…
sheet-not-found = Nincs találat
sheet-match = { $current } / { $total }
sheet-match-more = { $current } / { $total }+
sheet-copy-too-much = Ennyi cella nem másolható egyszerre. Legfeljebb { $limit } cellát jelöljön ki.
sheet-copy-failed = Nem sikerült másolni: { $error }
sheet-read-failed = Az Apochromatic nem tudja beolvasni ezt a táblázatot
sheet-changed = A fájl megváltozott
sheet-changed-detail = Egy másik program módosította, miközben meg volt nyitva. Az új tartalom megtekintéséhez töltse be újra.
sheet-reload = Újratöltés
sheet-go-to = Ugrás cellára vagy sorra
sheet-smaller = Kicsinyítés
sheet-larger = Nagyítás
sheet-zoom = { $percent }%
sheet-actual-size = Tényleges méret
sheet-open-as-text = Megnyitás szövegként
sheet-settings = Beállítások
sheet-export-csv = Exportálás CSV-ként…
sheet-exporting = Exportálás: { $percent }%
sheet-export-same-file = válasszon másik nevet; a munkalap beolvasása ebből a fájlból történik
sheet-export-too-long = az egyik cella több szöveget tartalmaz, mint amennyi kiírható
sheet-cell-empty = Ez a cella üres
sheet-cell-clipped = Csak az első { $count } karakter látható. Másoláskor az összes átkerül.
sheet-cell-value = Tárolt érték
sheet-cell-formula = Képlet
sheet-chart = Ez a lap egy diagram
sheet-chart-detail = Az Apochromatic a munkafüzet celláit jeleníti meg, a diagramjait nem.
sheet-cut-off = A fájl sérült: a további sorok nem olvashatók
sheet-missing = Nem látható: { $list }
sheet-missing-charts =
    { $count ->
        [one] { $count } diagram
       *[other] { $count } diagram
    }
sheet-missing-pictures =
    { $count ->
        [one] { $count } kép
       *[other] { $count } kép
    }
sheet-missing-shapes =
    { $count ->
        [one] { $count } alakzat
       *[other] { $count } alakzat
    }
sheet-missing-comments =
    { $count ->
        [one] { $count } megjegyzés
       *[other] { $count } megjegyzés
    }
sheet-missing-conditional = feltételes formázás
sheet-missing-sparklines = értékgörbék
sheet-missing-table-colors = táblázatszínek
sheet-missing-sheets =
    { $count ->
        [one] { $count } rejtett munkalap
       *[other] { $count } rejtett munkalap
    }

## Text editor

editor-text = Szöveg
editor-position = { $line }. sor, { $column }. oszlop
editor-vim-normal = NORMAL
editor-vim-insert = INSERT
editor-vim-visual = VISUAL
editor-vim-visual-line = VISUAL LINE
editor-vim-unknown = Nem szerkesztőparancs: { $command }
editor-vim-not-found = Nincs találat: { $text }
editor-too-large = Ez a fájl túl nagy ahhoz, hogy szövegként meg lehessen nyitni.
editor-read-only = Csak olvasható: az egyik sor túl hosszú a szerkesztéshez
editor-changed-elsewhere = Egy másik alkalmazás módosította ezt a fájlt. Mentéskor a szerkesztései felülírják a szövegét; a korábbi szöveg a „Visszaállítás korábbi változatra” alatt megmarad.
editor-save-failed = Nem sikerült menteni a fájlt: { $error }
editor-keep-failed = Nem sikerült megtartani a fájl korábbi változatát: { $error }
editor-saving-stopped = A mentés leállt
editor-revert-to = Visszaállítás korábbi változatra
editor-no-versions-kept = Még nincsenek korábbi változatok. Az első módosítás mentésekor a fájl eredeti állapota megmarad.
editor-revert = Visszaállítás
editor-no-versions = Nincs hely a változatok tárolására
editor-revert-failed = Nem sikerült visszaállítani: { $error }
editor-reverting-stopped = A visszaállítás leállt

## Image details

image-meta-camera = Fényképezőgép
image-meta-exposure = Expozíció
image-meta-image = Kép
image-meta-make = Gyártó
image-meta-model = Modell
image-meta-lens = Objektív
image-meta-exposure-time = Expozíciós idő
image-meta-f-number = Rekeszérték
image-meta-iso = ISO
image-meta-focal-length = Gyújtótávolság
image-meta-exposure-bias = Expozíciókorrekció
image-meta-flash = Vaku
image-meta-date-taken = Készítés dátuma
image-meta-orientation = Tájolás
image-meta-color-space = Színtér
image-meta-software = Szoftver
image-meta-artist = Alkotó
image-meta-copyright = Szerzői jog
image-meta-seconds = { $value } mp
image-meta-millimeters = { $value } mm
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Normál
    [2] Vízszintesen tükrözve
    [3] 180°-kal elforgatva
    [4] Függőlegesen tükrözve
    [5] Vízszintesen tükrözve, 90°-kal elforgatva az óramutató járásával ellentétesen
    [6] 90°-kal elforgatva az óramutató járásával megegyezően
    [7] Vízszintesen tükrözve, 90°-kal elforgatva az óramutató járásával megegyezően
    [8] 90°-kal elforgatva az óramutató járásával ellentétesen
   *[other] Ismeretlen ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Villant
   *[no] Nem villant
}{ $mode ->
    [on] , kényszerített mód
    [off] , kikapcsolt mód
    [auto] , automatikus mód
   *[unknown] {""}
}{ $redeye ->
    [yes] , vörösszemhatás-csökkentés
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Kalibrálatlan
   *[other] Egyéb ({ $code })
}

## Errors

error-pdf-open = a dokumentum nem nyitható meg: { $detail }
error-pdf-page-out-of-range = nincs { $page }. oldal
error-pdf-password-protected = a dokumentum jelszóval védett; nyissa meg, és inkább az oldalait másolja
error-pdf-no-pages = nincsenek kinyerhető oldalak
error-pdf-crop-outside = a körülvágási terület az oldalon kívül esik
error-pdf-closed = a dokumentum bezárult
error-pdf-saved-unreadable = a mentett dokumentum már nem nyitható meg
error-image-read = a fájl nem olvasható: { $detail }
error-image-invalid = a kép sérült vagy érvénytelen: { $detail }
error-image-missing-library = a formátum megnyitásához szükséges könyvtár nincs telepítve: { $library }
error-image-unsupported = ez a képformátum még nem támogatott: { $format }
error-image-encode = a kép nem kódolható: { $detail }
error-exif-malformed = az EXIF-adatok hibásak
error-settings-read = a beállítások nem olvashatók: { $detail }
error-settings-invalid = érvénytelen beállítások: { $detail }
error-remove-location = nem sikerült eltávolítani a helyadatokat: { $error }
error-location-unsupported = helyadatok JPEG-, PNG-, WebP- és TIFF-fájlokból távolíthatók el
error-xmp-unsupported = kulcsszavak és leírások csak JPEG-, PNG- és WebP-fájlokba menthetők

## Formats

format-camera-raw = Nyers RAW

## The macOS menu bar, named as in macOS's own apps.
menu-about = Az Apochromatic névjegye
menu-settings = Beállítások…
menu-services = Szolgáltatások
menu-hide = Apochromatic elrejtése
menu-hide-others = Többi elrejtése
menu-show-all = Az összes megjelenítése
menu-quit = Kilépés az Apochromaticból
menu-file = Fájl
menu-open = Megnyitás…
menu-close = Ablak bezárása
menu-export = Exportálás…
menu-print = Nyomtatás…
menu-edit = Szerkesztés
menu-undo = Visszavonás
menu-redo = Ismétlés
menu-cut = Kivágás
menu-copy = Másolás
menu-paste = Beillesztés
menu-select-all = Az összes kijelölése
menu-find = Keresés
menu-find-next = Következő keresése
menu-find-previous = Előző keresése
menu-view = Nézet
menu-hide-sidebar = Oldalsáv elrejtése
menu-thumbnails = Miniatűrök
menu-contents = Tartalomjegyzék
menu-notes = Kiemelések és jegyzetek
menu-bookmarks = Könyvjelzők
menu-zoom-in = Nagyítás
menu-zoom-out = Kicsinyítés
menu-actual-size = Tényleges méret
menu-zoom-to-fit = Méretezés az ablakhoz
menu-inspector = Felügyelő megjelenítése
menu-slideshow = Diavetítés
menu-full-screen = Teljes képernyő
menu-exit-full-screen = Kilépés a teljes képernyőből
menu-go = Ugrás
menu-next-page = Következő oldal
menu-previous-page = Előző oldal
menu-go-to-page = Ugrás oldalra…
menu-bookmark = Könyvjelző hozzáadása
menu-tools = Eszközök
menu-markup = Jelölés eszközsor megjelenítése
menu-rotate-left = Forgatás balra
menu-rotate-right = Forgatás jobbra
menu-crop = Körülvágás
menu-adjust-color = Színek módosítása…
menu-window = Ablak
menu-minimize = Kis méret
menu-zoom = Nagyítás/kicsinyítés
menu-bring-all-to-front = Az összes előtérbe hozása

settings-tab-general = Általános
tray-open = Az Apochromatic megnyitása
