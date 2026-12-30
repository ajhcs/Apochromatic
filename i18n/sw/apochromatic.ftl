# Apochromatic's interface text in Swahili (Kiswahili), translated from i18n/en/Apochromatic.ftl.
#
# A first draft, open to further review. Keys, section headings and `{ $name }` values
# stay as in English; only the text after `=` is translated.
#
# Terms used throughout: markup = alama, note = dokezo (plural madokezo),
# highlight = kiangazio (verb angazia), annotation = ufafanuzi,
# redact/redaction = ficha/ufichaji, inspector = kikaguzi,
# zoom in/out = vuta karibu/sogeza mbali, bookmark = alamisho,
# page = ukurasa (plural kurasa), export = hamisha, revert = rejesha,
# undo/redo = tendua/rudia. Buttons and menu items use the imperative
# (Hifadhi, Ghairi); labels use nouns. Units follow the number's noun
# order of Swahili (kurasa 3, pikseli 12).

## Language

language-name = Kiswahili

## Common

common-cancel = Ghairi
common-close = Funga
common-save = Hifadhi

## Settings

settings-title = Mipangilio
settings-appearance = Mwonekano
settings-windows = Madirisha
settings-default-app = Programu chaguomsingi
settings-default-app-note = Fanya Apochromatic iwe programu inayofungua PDF, picha, michoro ya SVG na faili za Markdown.
settings-default-app-note-windows = Windows hukuruhusu kuchagua programu chaguomsingi katika Mipangilio yake tu. Kitufe hiki kinafungua ukurasa wa Apochromatic huko.
settings-default-app-note-macos = macOS hukuomba uthibitishe kila aina: PDF, PNG, JPEG, HEIC, GIF, TIFF, WebP na AVIF.
settings-default-app-status = Aina za faili { $set } kati ya { $total } hufunguka kwa Apochromatic.
settings-default-app-button = Fanya Chaguomsingi
settings-default-app-button-windows = Fungua Mipangilio
settings-default-app-no-entry = Kiingizo cha eneo-kazi cha Apochromatic hakijasakinishwa, kwa hivyo mfumo hauwezi kufungua faili kwacho. Sakinisha Apochromatic kutoka kwa kifurushi au kwa scripts/install.sh.
settings-default-app-no-bundle = Fungua Apochromatic kutoka Apochromatic.app ili uifanye kuwa chaguomsingi.
settings-default-app-failed = Imeshindwa kufanya Apochromatic kuwa chaguomsingi: { $error }
settings-storage = Hifadhi ya faili
settings-version = Apochromatic { $version } ({ $build })
settings-version-development = Apochromatic { $version } (toleo la usanidi, { $build })

## Markup toolbar

markup-tool-select = Chagua
markup-tool-area = Uteuzi wa mstatili
markup-tool-sketch = Mchoro huru
markup-tool-draw = Chora
markup-tool-mark = Weka alama
markup-tool-notation = Wino
markup-pdf-text = Maandishi ya PDF
markup-notation-help = Chagua maandishi kwanza au buruta kwenye ukurasa.
markup-notation-drag = Buruta kwenye picha ili kuweka alama.
markup-notation-bracket = Mabano mraba
markup-notation-crossed-off = Weka alama ya X
markup-notation-circle = Duara
markup-notation-box = Kisanduku
markup-tool-shapes = Maumbo
markup-tool-text-box = Kisanduku cha maandishi
markup-tool-note = Toa maoni
markup-comments-help = Bofya ili kubandika, buruta ili kuchagua eneo au chagua maandishi kwanza.
markup-comments-place = Maoni yahifadhiwe wapi?
markup-comments-local = Faili kwenye kifaa
markup-comments-local-help = PDF haibadiliki. Ifungue tena hapa.
markup-comments-pdf = Ndani ya PDF
markup-comments-pdf-help = Yeyote aliye na PDF anaweza kuyasoma.
markup-review-failed = Imeshindwa kutumia maoni kwenye kifaa. { $error }
markup-finish-comment = Kwanza hifadhi au ghairi maoni yako.
markup-comment-saving = Maoni yako bado yanahifadhiwa. Unaweza kuendelea kusoma. Utaweza kuhariri tena yakimaliza kuhifadhiwa.
pdf-close-unsaved = Funga bila kuhifadhi mabadiliko?
markup-copy-combined = Nakili alama za PDF na maoni kwenye kifaa
markup-copy-pending = Alama zimebadilika. Jaribu kunakili tena baada ya muda mfupi.
markup-review-unsaved = PDF imehifadhiwa, lakini faili ya maoni haikuweza kusasishwa. Jaribu tena kabla ya kufunga ili uweze kuendelea kuona maoni yako kwenye kifaa.
markup-retry = Jaribu tena
pages-local-copy = Kurasa zimenakiliwa. Maoni yake yaliyo kwenye kifaa yanabaki na PDF asili.
markup-copy-marks = Nakili alama
markup-marks-copied = { $count ->
    [one] Alama { $count } imenakiliwa
   *[other] Alama { $count } zimenakiliwa
}
markup-no-marks = Hakuna alama za kunakili
markup-marks-failed = Imeshindwa kusoma alama
pages-redact-marking = Maandishi uliyochagua bado yanawekewa alama. Jaribu tena baada ya muda mfupi.
markup-tool-sign = Weka sahihi
markup-tool-redact = Ficha
markup-apply = Tekeleza
markup-apply-redactions = Tekeleza ufichaji
markup-shape-style = Mtindo wa umbo
markup-border-color = Rangi ya mpaka
markup-fill-color = Rangi ya kujaza
markup-text-style = Mtindo wa maandishi
markup-text-bold = Herufi nzito
markup-text-italic = Italiki
markup-text-box-color = Rangi ya kisanduku
markup-delete = Futa
markup-undo = Tendua
markup-redo = Rudia

## Markup menus

markup-shape-rectangle = Mstatili
markup-shape-rounded-rectangle = Mstatili wenye Pembe za Mviringo
markup-shape-oval = Duaradufu
markup-shape-line = Mstari
markup-shape-arrow = Mshale
markup-shape-star = Nyota
markup-shape-polygon = Poligoni
markup-shape-speech-bubble = Kiputo cha Maneno
markup-shape-loupe = Lenzi ya kukuza
markup-shape-mask = Kifuniko
markup-style-highlight = Kiangazio
markup-style-underline = Mstari chini
markup-style-strikethrough = Mstari katikati
markup-style-squiggly = Mstari wa mawimbi
markup-menu-color = Rangi
markup-menu-font = Fonti
markup-menu-size = Ukubwa
markup-menu-alignment = Mpangilio
markup-line-width = pointi { $width }
markup-dashed = Vistari

## Notes

markup-kind-note = Dokezo
markup-kind-text-box = Kisanduku cha maandishi
markup-kind-stamp = Muhuri
markup-kind-redaction = Ufichaji
markup-kind-shape = Umbo
markup-note-delete = Futa dokezo
markup-note-done = Nimemaliza
markup-note-placeholder = Ongeza maoni…
markup-notes-empty = Hakuna viangazio wala madokezo
markup-notes-empty-hint = Viangazio, madokezo na visanduku vya maandishi huonekana hapa.
markup-notes-page = Ukurasa { $page }

## Markup errors

markup-change-failed = Imeshindwa kubadilisha hati: { $error }
markup-copy-area-failed = Imeshindwa kunakili eneo: { $error }
markup-document-closed = hati imefungwa
markup-render-area-failed = imeshindwa kuonyesha eneo
markup-copy-stopped = kunakili kumesimama

## Signatures

signature-menu-empty = Bado hakuna sahihi.
signature-delete = Futa sahihi
signature-create = Unda Sahihi…
signature-dialog-title = Unda Sahihi
signature-tab-draw = Chora
signature-tab-type = Andika
signature-tab-image = Picha
signature-draw-hint = Weka sahihi kwenye mstari kwa kipanya, kalamu au padi ya kugusa.
signature-your-name = Jina lako
signature-image-hint = Chagua picha au skani ya sahihi yako kwenye karatasi nyeupe.
signature-choose-image = Chagua Picha…
signature-description = Maelezo, kama Jina kamili au Herufi za mwanzo
signature-clear = Futa yote
signature-ink = Wino
signature-thickness = Unene
signature-sign-first = Weka sahihi kwanza, kisha uhifadhi.
signature-default-name = Sahihi { $number }
signature-change-failed = Imeshindwa kubadilisha sahihi: { $error }
signature-no-data-folder = hakuna folda ya data: HOME haijawekwa
signature-removing-stopped = kuondoa kumesimama
signature-saving-stopped = kuhifadhi kumesimama
signature-reading-stopped = kusoma kumesimama
signature-not-an-image = faili hiyo si picha ambayo Apochromatic inaweza kusoma
signature-no-frames = picha haina fremu
signature-not-found = hakuna sahihi iliyopatikana kwenye picha

## Dragging

drag-pages-need-document = Kurasa zinaweza kudondoshwa kwenye hati.
drag-image-unsupported = Apochromatic haiwezi kufungua picha hii.
drag-area-failed = Imeshindwa kuburuta eneo: { $error }
drag-pages-failed = Imeshindwa kuburuta kurasa: { $error }
drag-start-failed = Imeshindwa kuanza kuburuta.
drag-file-pages = Kurasa
drag-file-one-page = { $name } (ukurasa { $page })
drag-file-page-range = { $name } (kurasa { $first }–{ $last })
drag-file-image = Picha
drop-pdf-title = Ongeza kwenye hati hii?
drop-pdf-body = Ongeza “{ $name }” mwishoni mwa hati hii, au uifungue katika dirisha lake?
drop-pdfs-body = { $count ->
    [one] Ongeza PDF hii mwishoni mwa hati hii, au uifungue katika dirisha lake?
   *[other] Ongeza PDF hizi { $count } mwishoni mwa hati hii, au ufungue kila moja katika dirisha lake?
}
drop-pdf-add = Ongeza Mwishoni
drop-pdf-open = Fungua Kando

## PDF window

pdf-opening = Inafungua…
pdf-open-failed = Apochromatic haiwezi kufungua hati hii
pdf-no-pages = Hati haina kurasa.
pdf-document-closed = hati imefungwa
pdf-keep-original-failed = imeshindwa kuhifadhi toleo asili: { $error }
pdf-save-failed = Imeshindwa kuhifadhi: { $error }
pdf-nothing-to-paste = Hakuna kitu cha kubandika.
pdf-pasting-stopped = kubandika kumesimama
pdf-file-dialog-failed = Imeshindwa kuonyesha kidirisha cha faili: { $error }
pdf-bookmarks-no-home = Alamisho haziwezi kuhifadhiwa: HOME haijawekwa
pdf-bookmarks-save-failed = Imeshindwa kuhifadhi alamisho: { $error }
pdf-bookmark-page = Ukurasa { $page }

pdf-password-protected = “{ $name }” imelindwa kwa nenosiri
pdf-password = Nenosiri
pdf-password-wrong = Nenosiri si sahihi. Jaribu tena.
pdf-unlock = Fungua kufuli

pdf-sidebar = Upau wa pembeni
pdf-page-of = kati ya { $count }
pdf-zoom-out = Sogeza mbali
pdf-zoom-in = Vuta karibu
pdf-zoom-percent = { $percent }%
pdf-fit-page = Tosheleza ukurasa
pdf-fit-width = Tosheleza upana
pdf-actual-size = Ukubwa halisi
pdf-view-continuous = Usogezaji endelevu
pdf-view-single-page = Ukurasa mmoja
pdf-view-two-pages = Kurasa mbili
pdf-undo = Tendua
pdf-redo = Rudia
pdf-rotate-left = Zungusha kushoto
pdf-rotate-right = Zungusha kulia
pdf-inspector = Kikaguzi
pdf-markup = Alama
pdf-export = Hamisha
pdf-settings = Mipangilio

pdf-search = Tafuta
pdf-search-not-found = Haikupatikana
pdf-searching = Inatafuta…
pdf-search-match = { $current } kati ya { $total }
pdf-search-match-more = { $current } kati ya { $total }+

pdf-inspector-file = Faili
pdf-inspector-document = Hati
pdf-inspector-title = Kichwa
pdf-inspector-author = Mwandishi
pdf-inspector-subject = Mada
pdf-inspector-keywords = Maneno muhimu
pdf-inspector-created = Iliundwa
pdf-inspector-modified = Ilibadilishwa
pdf-inspector-application = Programu
pdf-inspector-producer = Kitengeneza PDF
pdf-inspector-version = Toleo
pdf-inspector-security = Usalama
pdf-inspector-not-encrypted = Haijasimbwa kwa njia fiche
pdf-inspector-encrypted = Imesimbwa kwa njia fiche ({ $method })
pdf-inspector-page-count = { $count ->
    [one] ukurasa { $count }
   *[other] kurasa { $count }
}
pdf-inspector-page-size = Ukubwa wa ukurasa
pdf-inspector-page-size-value = { $width_mm } × { $height_mm } mm ({ $width_in } × { $height_in } inchi)
pdf-loading = Inapakia…

pdf-tab-pages = Kurasa
pdf-tab-contents = Yaliyomo
pdf-tab-notes = Viangazio na madokezo
pdf-tab-bookmarks = Alamisho
pdf-no-outline = Hakuna jedwali la yaliyomo
pdf-no-outline-detail = Hati hii haina orodha ya vichwa.
pdf-no-bookmarks = Hakuna alamisho
pdf-no-bookmarks-detail = Bonyeza { $keys } ili kuweka alamisho kwenye ukurasa.
pdf-no-bookmarks-detail-unbound = Kurasa zenye alamisho huonekana hapa.
pdf-remove-bookmark = Ondoa alamisho

## Page editing

pages-menu = Kurasa
pages-insert-blank = Ingiza Ukurasa Tupu
pages-insert-file = Ingiza kutoka kwa Faili…
pages-copy = { $count ->
    [one] Nakili Ukurasa
   *[other] Nakili Kurasa
}
pages-paste = { $count ->
    [one] Bandika Ukurasa
   *[other] Bandika Kurasa { $count }
}
pages-crop = Punguza hadi Uteuzi
pages-select-all = Chagua Kurasa Zote
pages-delete = { $count ->
    [one] Futa Ukurasa
   *[other] Futa Kurasa
}
pages-apply-redactions = Tekeleza Ufichaji…
pages-no-copied = Hakuna kurasa zilizonakiliwa za kubandika.
pages-copied = { $count ->
    [one] Ukurasa { $count } umenakiliwa.
   *[other] Kurasa { $count } zimenakiliwa.
}
pages-copy-failed = Imeshindwa kunakili kurasa: { $error }
pages-reading-stopped = kusoma kumesimama
pages-image-unreadable = si picha ambayo Apochromatic inaweza kusoma
pages-read-failed = Imeshindwa kusoma faili: { $error }
pages-at-least-one = Hati inahitaji angalau ukurasa mmoja.
pages-crop-needs-area = Kwanza chagua eneo kwa zana ya uteuzi wa mstatili.
pages-change-failed = Imeshindwa kubadilisha kurasa: { $error }
pages-no-redactions = Hakukuwa na ufichaji wa kutekeleza.
pages-redactions-applied = { $count ->
    [one] Alama { $count } ya ufichaji imetekelezwa.
   *[other] Alama { $count } za ufichaji zimetekelezwa.
}
pages-forget-versions-failed = Imeshindwa kufuta matoleo ya awali: { $error }
pages-redact-title = Tekeleza ufichaji?
pages-redact-body = { $count ->
    [one] Maandishi, picha na michoro iliyo chini ya alama inaondolewa kwenye hati kabisa, na alama inakuwa kisanduku cheusi. Hatua hii haiwezi kutenduliwa, na matoleo ya awali ya faili hii ambayo Apochromatic huhifadhi yanafutwa.
   *[other] Maandishi, picha na michoro iliyo chini ya alama { $count } inaondolewa kwenye hati kabisa, na alama zinakuwa visanduku vyeusi. Hatua hii haiwezi kutenduliwa, na matoleo ya awali ya faili hii ambayo Apochromatic huhifadhi yanafutwa.
}
pages-redact-apply = Tekeleza

## PDF export

pages-export-title = Hamisha
pages-export-format = Umbizo
pages-export-reduce = Punguza ukubwa wa faili (picha kwa 150 dpi)
pages-export-flatten = Unganisha ufafanuzi na sehemu za fomu kwenye kurasa
pages-export-flatten-detail = Alama na sehemu zilizojazwa zinakuwa sehemu ya kurasa na haziwezi kuhaririwa tena. Alama za ufichaji ambazo bado hazijatekelezwa zinaachwa nje.
pages-export-encrypt = Simba kwa njia fiche kwa nenosiri
pages-export-password = Nenosiri
pages-export-verify-password = Thibitisha nenosiri
pages-export-resolution = Msongo wa picha
pages-export-dpi = { $dpi } dpi
pages-export-quality = Ubora
pages-export-quality-low = Chini
pages-export-quality-medium = Wastani
pages-export-quality-high = Juu
pages-export-quality-best = Bora zaidi
pages-export-one-file = Kurasa zote zinaingia kwenye faili moja.
pages-export-file-per-page = Kila ukurasa unahifadhiwa kama faili yake, yenye nambari baada ya jina unalochagua.
pages-export-selected-only = { $count ->
    [one] Ukurasa uliochaguliwa pekee
   *[other] Kurasa { $count } zilizochaguliwa pekee
}
pages-export-choose = Hamisha…
pages-export-no-password = Weka nenosiri.
pages-export-password-mismatch = Manenosiri hayalingani.
pages-export-file-name = { $name } (imehamishwa)
pages-export-untitled = hati
pages-export-same-file = Hamisha kwenye faili mpya; hati hii hujihifadhi yenyewe.
pages-export-exporting = Inahamisha “{ $name }”…
pages-export-done = “{ $name }” imehamishwa.
pages-export-done-images = { $count ->
    [one] Picha { $count } imehamishwa.
   *[other] Picha { $count } zimehamishwa.
}
pages-export-failed = Imeshindwa kuhamisha: { $error }
pages-export-stopped = kuhamisha kumesimama

## Start window

app-start-hint = Fungua faili au uidondoshe hapa.
app-start-open = Fungua faili
app-start-practice = Jaribu alama
app-start-practice-tip = Fanya mazoezi kwenye sampuli ya PDF
app-title-dev = { $title } (usanidi)
app-viewer-missing = { $kind }: kitazamaji hiki bado hakijatengenezwa.
app-cannot-open = Apochromatic haiwezi kufungua aina hii ya faili.
app-cannot-read = Apochromatic haiwezi kusoma faili hii: { $error }
app-kind-pdf = Hati ya PDF
app-kind-image = Picha ya { $format }
app-kind-svg = Mchoro wa SVG
app-kind-markdown = Hati ya Markdown
app-kind-text = Faili ya maandishi
app-file-dialog-failed = Imeshindwa kuonyesha kidirisha cha faili: { $error }

## Actions

action-open = Fungua
action-settings = Mipangilio

## Toolbar

app-toolbar-keep-shown = Onyesha upau wa zana kila wakati
app-toolbar-auto-hide = Ficha upau wa zana kielekezi kinapoondoka
app-toolbar-more = Zaidi

## File facts

app-fact-folder = Folda
app-fact-modified = Ilibadilishwa
app-size-bytes = baiti { $count }
app-size-kb = { $size } KB
app-size-mb = { $size } MB
app-size-gb = { $size } GB
app-size-tb = { $size } TB

## Links and clipboard

app-link-invalid = Kiungo { $uri } si sahihi: { $error }
app-link-open-failed = Imeshindwa kufungua { $uri }: { $error }
app-paste-needs-wl-clipboard = sakinisha wl-clipboard ili kubandika picha
app-copy-needs-wl-clipboard = sakinisha wl-clipboard ili kunakili picha
app-copy-no-pixels = eneo halina pikseli
app-copy-no-input = wl-copy haina ingizo
app-copy-failed = wl-copy imeshindwa
app-clipboard-open-failed = Imeshindwa kufungua ubao wa kunakili: { $error }
app-copy-image-failed = Imeshindwa kunakili picha: { $error }

## Printing

print-failed = Imeshindwa kuchapisha: { $error }
print-stopped = Uchapishaji umesimama
print-unavailable = Uchapishaji bado haupatikani kwenye mfumo huu.
print-no-window = Imeshindwa kuchapisha: hakuna dirisha la kuonyesha kidirisha cha kuchapisha juu yake
print-dialog-failed = Imeshindwa kuonyesha kidirisha cha kuchapisha: { $error }
print-job-not-started = printa haikuanza kazi
print-printer-stopped = printa imesimama
print-no-dialog = Uchapishaji unahitaji dirisha la kuchapisha la eneo-kazi, linalokuja na lango la eneo-kazi la XDG kama xdg-desktop-portal-gtk.
print-no-cups = Kuchapisha kwenye faili tu ndiko kunakofanya kazi: printa zinahitaji CUPS, ambayo haijasakinishwa.
print-cups-stopped = Kuchapisha kwenye faili tu ndiko kunakofanya kazi wakati CUPS, huduma ya uchapishaji, haifanyi kazi.
print-no-printer = Hakuna printa iliyowekwa, kwa hivyo kuchapisha kwenye faili tu ndiko kunakofanya kazi. Ongeza moja katika mipangilio ya printa au kwenye localhost:631.
print-not-set-up = { $printer } imepatikana kwenye mtandao lakini haijawekwa, kwa hivyo dirisha la kuchapisha huenda lisiifikie. Iongeze katika mipangilio ya printa au kwenye localhost:631.

## File dialogs

dialog-open = Fungua
dialog-filter-all = Faili zote zinazotumika
dialog-filter-pdf = Hati za PDF
dialog-filter-images = Picha
dialog-filter-svg = Michoro ya SVG
dialog-filter-markdown = Markdown
dialog-filter-text = Faili za maandishi
dialog-choose-signatures = Chagua folda ya sahihi
dialog-choose-versions = Chagua folda ya historia ya matoleo
dialog-choose-bookmarks = Chagua faili ya alamisho
dialog-choose-picture = Chagua picha

## Command line

usage-help =
    Matumizi: Apochromatic [FILE]...

    Kitazamaji cha faili za kila aina. Faili hufunguka katika madirisha ya
    Apochromatic inayoendeshwa, ambayo huanza ikihitajika.

    Chaguo:
      -h, --help     Onyesha msaada huu
      -V, --version  Onyesha toleo


## Settings, continued

settings-language = Lugha
settings-language-system = Chaguomsingi la mfumo: { $language }
settings-input-language = Lugha ya kuingiza
settings-input-language-system = Fuata mpangilio wa kibodi
settings-input-language-note = Huweka upande ambao sehemu tupu ya maandishi inaanzia. Maandishi unayoandika hubaki na mwelekeo wake.
settings-text-editor = Kihariri cha maandishi
settings-editor-font-system = Fonti ya mfumo ya upana usiobadilika
settings-vim = Miondoko ya Vim
settings-vim-note = Hariri kwa hali na amri za vim: Esc kwa hali ya kawaida, i kuandika, :w kuhifadhi.

settings-appearance-system = Mfumo
settings-appearance-light = Angavu
settings-appearance-dark = Giza
settings-document-font = Markdown
settings-document-font-note = Maandishi ya hati za Markdown.
settings-document-font-default = Chaguomsingi
settings-raw-font = Maandishi ghafi
settings-raw-font-note = Vizuizi vya msimbo, msimbo ndani ya mstari, faili za maandishi na chanzo cha Markdown. Fonti za upana usiobadilika pekee ndizo zinazoorodheshwa.
settings-system-accent = Tumia rangi ya msisitizo ya mfumo
settings-omarchy-note = Rangi zinatokana na rangi ya msisitizo ya “{ $theme }”.
settings-system-accent-note = Rangi zinatokana na rangi ya msisitizo ya mfumo.
settings-system-accent-none = Mfumo hauna rangi ya msisitizo, kwa hivyo Apochromatic inatumia rangi iliyochaguliwa hapa chini.
settings-accent-chosen-note = Rangi zinatokana na rangi iliyochaguliwa hapa chini.
settings-auto-hide = Ficha upau wa zana kielekezi kinapoondoka
settings-auto-hide-note = Upau wa zana huelea juu ya hati na hufichwa wakati kielekezi kiko nje ya dirisha.
settings-animations = Uhuishaji
settings-animations-note = Hati huteleza unapotembeza na kukuza.
settings-animations-reduced = Umezimwa wakati mfumo unaomba mwendo uliopunguzwa.
settings-corner-radius = Mviringo wa pembe
settings-corner-radius-note = Kwa vidirisha.
settings-corner-radius-value = pikseli { $radius }
settings-storage-signatures = Folda ya sahihi
settings-storage-versions = Folda ya historia ya matoleo
settings-storage-bookmarks = Faili ya alamisho
settings-storage-apply = Tekeleza
settings-storage-choose = Chagua…
settings-storage-note = Faili ambazo tayari ziko mahali pa zamani zinabaki pale; zihamishe ili uendelee kuzitumia. Mipangilio ya programu ya Apochromatic huhifadhiwa katika { $file }.
settings-save-failed = Imeshindwa kuhifadhi mipangilio: { $error }
settings-no-location = Hakuna mahali pa mipangilio: HOME haijawekwa
settings-full-path = Tumia njia kamili, kama ~/Documents/Apochromatic.
settings-path-is-folder = { $path } ni folda, si faili.
settings-folder-missing = Hakuna folda { $path }. Iunde kwanza, au uchague nyingine.
settings-path-is-file = { $path } ni faili, si folda.
settings-cannot-write = Apochromatic haiwezi kuandika katika { $path }: { $error }.

## Export dialog

export-title = Hamisha
export-format = Umbizo
export-quality = Ubora
export-size = Ukubwa
export-choose = Hamisha…
export-menu-export = Hamisha…
export-menu-print = Chapisha…
export-format-webp = WebP (bila upotevu)
export-format-unknown = picha
export-quality-low = Chini
export-quality-medium = Wastani
export-quality-high = Juu
export-quality-best = Bora zaidi
export-size-actual = Ukubwa halisi
export-size-scale = { $scale }×
export-size-pixels = pikseli { $width } × { $height }
export-dialog-failed = Imeshindwa kuonyesha kidirisha cha kuhifadhi: { $error }
export-done = { $path } imehamishwa
export-failed = Imeshindwa kuhamisha: { $error }
export-stopped = kuhamisha kumesimama

## Image window

image-marked-no-edit = Picha zenye alama haziwezi kuhaririwa. Hamisha ili kuhifadhi alama, au zifute na ufunge upau wa alama.

image-loading-stopped = kupakia kumesimama
image-reverting-stopped = kurejesha kumesimama
image-rendering-stopped = kuonyesha kumesimama
image-saving-stopped = kuhifadhi kumesimama
image-markup-stopped = uwekaji alama umesimama
image-no-version-store = Hakuna mahali pa kuhifadhi matoleo
image-revert-failed = Imeshindwa kurejesha: { $error }
image-read-failed = Imeshindwa kusoma { $path }: { $error }
image-keep-original-failed = Imeshindwa kuhifadhi toleo asili: { $error }
image-save-failed = Imeshindwa kuhifadhi { $path }: { $error }
image-markup-start-failed = Imeshindwa kuanzisha uwekaji alama: { $error }
image-cannot-edit = Uhuishaji na michoro ya SVG haiwezi kuhaririwa.
image-cannot-mark-up = Uhuishaji na michoro ya SVG haiwezi kuwekewa alama.
image-mark-up-wait = Subiri uhariri ukamilike, kisha uweke alama.
image-crop-needs-selection = Kwanza buruta uteuzi (zana ya Chagua), kisha upunguze.
image-size-needed = Weka upana na urefu kwa pikseli.
image-cannot-save-format = Mabadiliko ya “{ $name }” hayawezi kuhifadhiwa katika umbizo lake. Tumia Hamisha ({ $keys }).
image-cannot-save-format-unbound = Mabadiliko ya “{ $name }” hayawezi kuhifadhiwa katika umbizo lake. Tumia Hamisha.
image-cannot-export-animation = Uhuishaji bado hauwezi kuhamishwa.
image-drop-pages = Kurasa zinaweza kudondoshwa kwenye hati.
image-drag-failed = Imeshindwa kuanza kuburuta.
image-picture-save-failed = Imeshindwa kuhifadhi picha kwenye folda yako ya Vipakuliwa.
image-open-failed = Apochromatic haiwezi kufungua picha hii
image-opening = Inafungua…
image-name-mismatch-title = Jina halilingani na umbizo
image-name-mismatch = “{ $name }” itahifadhiwa kama faili ya { $format }, lakini jina lake linaishia na .{ $extension }. Huenda programu nyingine zisiifungue.
image-name-mismatch-no-extension = “{ $name }” itahifadhiwa kama faili ya { $format }, lakini jina lake halina kiendelezi. Huenda programu nyingine zisiifungue.
image-choose-again = Chagua Tena
image-save-as-is = Hifadhi Ilivyo
image-dimensions = { $width } × { $height }
image-frame-position = fremu { $current } kati ya { $total }
image-position = { $current } kati ya { $total }
image-edited = imehaririwa
image-sidebar = Upau wa pembeni
image-zoom-out = Sogeza mbali
image-zoom-in = Vuta karibu
image-zoom = { $percent }%
image-fit = Tosheleza dirisha
image-actual-size = Ukubwa halisi
image-undo = Tendua
image-redo = Rudia
image-rotate-left = Zungusha kushoto
image-rotate-right = Zungusha kulia
image-flip-horizontal = Geuza mlalo
image-flip-vertical = Geuza wima
image-select = Uteuzi wa mstatili
image-crop = Punguza hadi uteuzi
image-adjust-size-tool = Rekebisha ukubwa
image-adjust-color-tool = Rekebisha rangi
image-inspector = Kikaguzi
image-markup = Alama
image-export = Hamisha
image-settings = Mipangilio
image-adjust-color = Rekebisha Rangi
image-adjust-size = Rekebisha Ukubwa
image-exposure = Mwangaza
image-contrast = Utofautishaji
image-saturation = Ukolezaji
image-temperature = Joto
image-tint = Kivuli cha rangi
image-sepia = Sepia
image-sharpness = Ukali
image-levels = Viwango
image-black-point = Kiwango cha weusi
image-midtones = Toni za kati
image-white-point = Kiwango cha weupe
image-reset-all = Weka Upya Zote
image-current-size = Ukubwa wa sasa: pikseli { $width } × { $height }
image-width = Upana
image-height = Urefu
image-scale-proportionally = Badilisha kwa uwiano
image-resize = Badilisha ukubwa
image-inspector-loading = Inapakia…
image-file = Faili
image-format = Umbizo
image-dimensions-label = Vipimo
image-pixels = pikseli { $width } × { $height }
# Which picture of a camera's RAW file is on screen: the label, and its two
# values. The preview is the JPEG that the camera stored in the file.
image-raw-shown = Picha inayoonyeshwa
image-raw-camera = Onyesho la awali la kamera
image-raw-developed = Imetengenezwa kutoka RAW
image-no-camera = Hakuna taarifa za kamera.
image-location = Mahali
image-remove-location = Ondoa Taarifa za Mahali
image-no-location = Hakuna taarifa za mahali.
image-keywords-description = Maneno Muhimu na Maelezo
image-keywords-hint = Maneno muhimu, yakitenganishwa kwa koma
image-description = Maelezo
image-keywords-unsupported = Maneno muhimu yanaweza kuhifadhiwa katika faili za JPEG, PNG na WebP.
image-revert-to = Rejesha Hadi
image-no-versions = Hakuna matoleo ya awali.
image-revert = Rejesha
image-size-kb = { $size } KB
image-size-mb = { $size } MB
image-close-title = Funga bila kuhamisha alama?
image-close-body = { $count ->
    [one] Alama kwenye picha hudumu tu wakati dirisha lake liko wazi. Hamisha picha ili kuzihifadhi: alama huchorwa kwenye nakala unayohifadhi.
   *[other] Alama kwenye picha hudumu tu wakati madirisha yake yako wazi. Hamisha kila picha ili kuzihifadhi: alama huchorwa kwenye nakala unayohifadhi.
}
image-close-anyway = Funga Hata Hivyo

## Markdown

markdown-read-failed = Apochromatic haiwezi kusoma faili hii
markdown-draw-failed = Imeshindwa kuchora hati
markdown-export-size = Hati nzima, pikseli { $width } × { $height }
markdown-not-found = Haikupatikana
markdown-match = { $current } kati ya { $total }
markdown-search = Tafuta
markdown-smaller-text = Maandishi madogo zaidi
markdown-larger-text = Maandishi makubwa zaidi
markdown-zoom = { $percent }%
markdown-actual-size = Ukubwa halisi
markdown-limit-width = Weka kikomo cha upana wa maandishi
markdown-edit-source = Hariri chanzo
# The bar over text selected in the document: inline code, and text with its styles taken off.
markdown-format-code = Msimbo
markdown-format-plain = Maandishi ya kawaida
# The selection's link, its address and taking it off; then what the selected paragraphs become.
markdown-format-link = Kiungo
markdown-format-link-address = Anwani ya kiungo
markdown-format-unlink = Ondoa kiungo
markdown-format-body = Maandishi ya kawaida
markdown-format-heading = Kichwa { $level }
markdown-format-bullets = Orodha ya vitone
markdown-format-numbers = Orodha ya namba
markdown-format-tasks = Orodha ya kazi
markdown-format-quote = Nukuu
markdown-format-code-block = Kizuizi cha msimbo
markdown-format-rule = Mstari mlalo
markdown-link-go = Nenda
markdown-table-insert = Weka jedwali
markdown-table-row = Safu mlalo
markdown-table-row-above = Weka safu mlalo juu
markdown-table-row-below = Weka safu mlalo chini
markdown-table-row-delete = Futa safu mlalo
markdown-table-column = Safu wima
markdown-table-column-left = Weka safu wima kushoto
markdown-table-column-right = Weka safu wima kulia
markdown-table-column-delete = Futa safu wima
markdown-table-align-left = Panga kushoto
markdown-table-align-center = Panga katikati
markdown-table-align-right = Panga kulia
markdown-table-delete = Futa jedwali
markdown-image-insert = Weka picha
markdown-image-description = Maelezo
markdown-image-edit = Hariri picha
markdown-image-replace = Chagua picha nyingine
markdown-image-delete = Futa picha
markdown-inspector = Kikaguzi
markdown-export = Hamisha
markdown-settings = Mipangilio
markdown-file = Faili
markdown-document = Hati
markdown-words = Maneno
markdown-lines = Mistari
markdown-pictures = Picha

## Spreadsheet window

sheet-rows = { $count ->
    [one] Safu mlalo { $shown }
   *[other] Safu mlalo { $shown }
}
sheet-rows-estimate = takriban safu mlalo { $shown }
sheet-selection-size = Zilizochaguliwa: { $rows_text } × { $columns_text }
sheet-sum = Jumla { $value }
sheet-average = Wastani { $value }
sheet-row-bubble = Safu mlalo { $row }
sheet-search = Tafuta
sheet-searching = Inatafuta…
sheet-not-found = Haikupatikana
sheet-match = { $current } kati ya { $total }
sheet-match-more = { $current } kati ya { $total }+
sheet-copy-too-much = Hizo ni nyingi mno kunakiliwa kwa mara moja. Chagua hadi seli { $limit }.
sheet-copy-failed = Imeshindwa kunakili: { $error }
sheet-read-failed = Apochromatic haiwezi kusoma lahajedwali hii
sheet-changed = Faili imebadilika
sheet-changed-detail = Programu nyingine iliibadilisha ilipokuwa imefunguliwa. Ipakie tena ili uone maudhui mapya.
sheet-reload = Pakia tena
sheet-go-to = Nenda kwenye seli au safu mlalo
sheet-smaller = Punguza
sheet-larger = Kuza
sheet-zoom = { $percent }%
sheet-actual-size = Ukubwa halisi
sheet-open-as-text = Fungua kama maandishi
sheet-settings = Mipangilio
sheet-export-csv = Hamisha kama CSV…
sheet-exporting = Inahamisha { $percent }%
sheet-export-same-file = chagua jina lingine; laha inasomwa kutoka faili hii
sheet-export-too-long = seli moja ina maandishi mengi kuliko yanayoweza kuandikwa
sheet-cell-empty = Seli hii ni tupu
sheet-cell-clipped = Herufi { $count } za kwanza pekee ndizo zinaonyeshwa. Kunakili huchukua zote.
sheet-cell-value = Thamani iliyohifadhiwa
sheet-cell-formula = Fomula
sheet-chart = Laha hii ni chati
sheet-chart-detail = Apochromatic huonyesha seli za kitabu cha kazi, si chati zake.
sheet-cut-off = Faili imeharibika: safu zinazofuata haziwezi kusomwa
sheet-missing = Hazijaonyeshwa: { $list }
sheet-missing-charts = { $count ->
    [one] chati { $count }
   *[other] chati { $count }
}
sheet-missing-pictures = { $count ->
    [one] picha { $count }
   *[other] picha { $count }
}
sheet-missing-shapes = { $count ->
    [one] umbo { $count }
   *[other] maumbo { $count }
}
sheet-missing-comments = { $count ->
    [one] maoni { $count }
   *[other] maoni { $count }
}
sheet-missing-conditional = uumbizaji wa masharti
sheet-missing-sparklines = chati ndogo za seli
sheet-missing-table-colors = rangi za jedwali
sheet-missing-sheets = { $count ->
    [one] laha { $count } iliyofichwa
   *[other] laha { $count } zilizofichwa
}

## Text editor

editor-text = Maandishi
editor-position = Mstari { $line }, Safu { $column }
editor-vim-normal = NORMAL
editor-vim-insert = INSERT
editor-vim-visual = VISUAL
editor-vim-visual-line = VISUAL LINE
editor-vim-unknown = Si amri ya kihariri: { $command }
editor-vim-not-found = Haikupatikana: { $text }
editor-too-large = Faili hii ni kubwa mno kuweza kufunguliwa kama maandishi.
editor-read-only = Kusoma tu: mstari mmoja ni mrefu mno kuhaririwa
editor-changed-elsewhere = Programu nyingine imebadilisha faili hii. Mabadiliko yako yakihifadhiwa yatachukua nafasi ya maandishi yake; maandishi iliyokuwa nayo yanabaki katika Rejesha Hadi.
editor-save-failed = Imeshindwa kuhifadhi faili: { $error }
editor-keep-failed = Imeshindwa kuhifadhi toleo la awali la faili: { $error }
editor-saving-stopped = Kuhifadhi kumesimama
editor-revert-to = Rejesha Hadi
editor-no-versions-kept = Bado hakuna matoleo ya awali. Faili kama ilivyokuwa hutunzwa badiliko la kwanza linapohifadhiwa.
editor-revert = Rejesha
editor-no-versions = Hakuna mahali pa kuhifadhi matoleo
editor-revert-failed = Imeshindwa kurejesha: { $error }
editor-reverting-stopped = Kurejesha kumesimama

## Image details

image-meta-camera = Kamera
image-meta-exposure = Mwangaza
image-meta-image = Picha
image-meta-make = Mtengenezaji
image-meta-model = Muundo
image-meta-lens = Lenzi
image-meta-exposure-time = Muda wa mwangaza
image-meta-f-number = Namba ya F
image-meta-iso = ISO
image-meta-focal-length = Urefu wa fokasi
image-meta-exposure-bias = Fidia ya mwangaza
image-meta-flash = Fleshi
image-meta-date-taken = Tarehe ilipopigwa
image-meta-orientation = Mkao
image-meta-color-space = Nafasi ya rangi
image-meta-software = Programu
image-meta-artist = Msanii
image-meta-copyright = Hakimiliki
image-meta-seconds = sekunde { $value }
image-meta-millimeters = milimita { $value }
image-meta-ev = { $value } EV
image-meta-orientation-value = { $value ->
    [1] Kawaida
    [2] Imegeuzwa kwa mlalo
    [3] Imezungushwa 180°
    [4] Imegeuzwa kwa wima
    [5] Imegeuzwa kwa mlalo, imezungushwa 90° kinyume cha saa
    [6] Imezungushwa 90° kisaa
    [7] Imegeuzwa kwa mlalo, imezungushwa 90° kisaa
    [8] Imezungushwa 90° kinyume cha saa
   *[other] Haijulikani ({ $value })
}
image-meta-flash-value = { $fired ->
    [yes] Iliwaka
   *[no] Haikuwaka
}{ $mode ->
    [on] , imelazimishwa kuwaka
    [off] , imezimwa
    [auto] , otomatiki
   *[unknown] {""}
}{ $redeye ->
    [yes] , kupunguza macho mekundu
   *[no] {""}
}
image-meta-color-space-value = { $space ->
    [srgb] sRGB
    [adobe] Adobe RGB
    [uncalibrated] Haijasawazishwa
   *[other] Nyingine ({ $code })
}

## Errors

error-pdf-open = haiwezi kufungua hati: { $detail }
error-pdf-page-out-of-range = ukurasa { $page } haupo
error-pdf-password-protected = hati imelindwa kwa nenosiri; ifungue na unakili kurasa zake badala yake
error-pdf-no-pages = hakuna kurasa za kutoa
error-pdf-crop-outside = eneo la kupunguza liko nje ya ukurasa
error-pdf-closed = hati imefungwa
error-pdf-saved-unreadable = hati iliyohifadhiwa haifunguki tena
error-image-read = haiwezi kusoma faili: { $detail }
error-image-invalid = picha imeharibika au si sahihi: { $detail }
error-image-missing-library = kufungua umbizo hili kunahitaji { $library }, ambayo haijasakinishwa
error-image-unsupported = picha za { $format } bado hazitumiki
error-image-encode = haiwezi kusimba picha: { $detail }
error-exif-malformed = data ya EXIF ina hitilafu
error-settings-read = haiwezi kusoma mipangilio: { $detail }
error-settings-invalid = mipangilio si sahihi: { $detail }
error-remove-location = imeshindwa kuondoa mahali: { $error }
error-location-unsupported = taarifa za mahali zinaweza kuondolewa kwenye faili za JPEG, PNG, WebP na TIFF
error-xmp-unsupported = maneno muhimu na maelezo yanaweza kuhifadhiwa katika faili za JPEG, PNG na WebP pekee

## Formats

format-camera-raw = RAW ya kamera

## The macOS menu bar, named as in macOS's own apps.
menu-about = Kuhusu Apochromatic
menu-settings = Mipangilio…
menu-services = Huduma
menu-hide = Ficha Apochromatic
menu-hide-others = Ficha Nyingine
menu-show-all = Onyesha Zote
menu-quit = Ondoka kwenye Apochromatic
menu-file = Faili
menu-open = Fungua…
menu-close = Funga Dirisha
menu-export = Hamisha…
menu-print = Chapisha…
menu-edit = Hariri
menu-undo = Tendua
menu-redo = Rudia
menu-cut = Kata
menu-copy = Nakili
menu-paste = Bandika
menu-select-all = Chagua Zote
menu-find = Tafuta
menu-find-next = Tafuta Kinachofuata
menu-find-previous = Tafuta Kilichotangulia
menu-view = Mwonekano
menu-hide-sidebar = Ficha Upau wa Pembeni
menu-thumbnails = Vijipicha
menu-contents = Jedwali la Yaliyomo
menu-notes = Viangazio na Madokezo
menu-bookmarks = Alamisho
menu-zoom-in = Vuta Karibu
menu-zoom-out = Sogeza Mbali
menu-actual-size = Ukubwa Halisi
menu-zoom-to-fit = Kuza Kutosheleza
menu-inspector = Onyesha Kikaguzi
menu-slideshow = Onyesho la Slaidi
menu-full-screen = Ingia Skrini Nzima
menu-exit-full-screen = Toka kwenye Skrini Nzima
menu-go = Nenda
menu-next-page = Ukurasa Unaofuata
menu-previous-page = Ukurasa Uliotangulia
menu-go-to-page = Nenda kwenye Ukurasa…
menu-bookmark = Ongeza Alamisho
menu-tools = Zana
menu-markup = Onyesha Upau wa Zana za Alama
menu-rotate-left = Zungusha Kushoto
menu-rotate-right = Zungusha Kulia
menu-crop = Punguza
menu-adjust-color = Rekebisha Rangi…
menu-window = Dirisha
menu-minimize = Punguza Dirisha
menu-zoom = Kuza
menu-bring-all-to-front = Leta Zote Mbele

settings-tab-general = Jumla
tray-open = Fungua Apochromatic
