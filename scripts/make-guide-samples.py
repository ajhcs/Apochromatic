#!/usr/bin/env python3
"""Makes the files shown in the website's pictures: a community garden's
annual report in six languages, a form, a planting plan, a timer's settings
and a photo of a moonrise.

  python scripts/make-guide-samples.py OUT

Everything is made here, and the people, places, addresses and figures are
invented. It needs PyMuPDF, numpy and Pillow, and takes the report's fonts
from Windows. The test `guide_previews` takes the pictures.
"""

import sys
from io import BytesIO
from pathlib import Path

import fitz
import numpy as np
from PIL import Image, ImageDraw, ImageFont
from PIL.TiffImagePlugin import IFDRational

FONTS = Path(__file__).resolve().parents[1] / "crates/apochromatic/assets/fonts"
GREEN, RED, GOLD, PAPER = "#2f6b3a", "#a02c3c", "#d99a2b", "#f3f7f1"
A4 = fitz.paper_rect("a4")

# The report: a heading and its HTML for every page, with `#` lines as
# headings, `|` lines as tables, `>` as a quote and `~` as the chart.

ENGLISH = {
    "file": "Annual Report 2026",
    "fonts": ("NotoSerif-Regular.ttf", "segoeuib.ttf"),
    "name": "Pomegranate Community Garden",
    "title": "Annual Report 2026",
    "about": "The growing season, the budget, the new plots, and our plan for the year ahead",
    "contents": "Contents",
    "chart": "Water used each month, in thousands of gallons",
    "months": "Jan Feb Mar Apr May Jun Jul Aug Sep",
    "pages": [
        """# A Letter from the Chair
Dear friends and fellow gardeners,
This has been a year of growth in the most literal sense. We opened twelve new plots on the east side of the lot, finished installing drip irrigation, and held our first small farmers’ market, which now runs on the second Saturday of every month. Behind each of these milestones are countless volunteer hours, and first of all I want to thank you for them.
Alongside the successes came some real challenges. The July heat wave hit our tomatoes and eggplants hard, and the price of water rose by about 8%. In response, we moved watering to earlier in the day, put up shade cloth over the most heat-sensitive rows, and took a fresh look at our planting calendar, as described in Chapter 3.
> “A garden is a promise to the summer you have not met yet.” That line has hung on our gate since the first day, and this year it took on new meaning.
I invite all of you to read this report, ask questions, and share your ideas for next year. Our garden is exactly what we make of it.
Wishing you all a bountiful year,
<b>Juniper Vale</b>, Chair of the Association""",
        """# 1. The Season in Review
The growing season opened on March 7, when we planted eight young pomegranate trees along the north fence, and it ran through the winter squash harvest at the end of September. In all, the garden had <b>64</b> individual plots and 5 shared beds, tended by <b>112</b> active members.
## 1.1 Weather and Watering
Spring was milder and wetter than usual, but the summer was the hottest since we started keeping records. The new drip system, installed in May and June, cut water use by an estimated 30% on the plots connected to it. It runs two cycles a day, and three soil moisture sensors keep it from watering ground that is already wet.
~
## 1.2 Main Crops
The next page lists the harvest weighed at our shared scale. Many plot holders do not weigh what they pick, so the figures mostly reflect the shared beds.""",
        """# The Harvest in Figures
Weighed at the shared scale, in pounds, from May to September.
| Crop | 2025 | 2026 | Change
| Tomatoes | 640 | 590 | −8%
| Peppers | 210 | 264 | +26%
| Summer squash | 385 | 431 | +12%
| Beans | 122 | 140 | +15%
| Greens | 240 | 318 | +33%
| Pomegranates | 55 | 72 | +31%
A third of it went to the food pantry on Mill Street, which collected twice a week. The rest was shared out on Saturday mornings.
> The greens did best under the new shade cloth, and went on into July for the first time.""",
        """# 2. Plots and Members
Every plot was taken by the middle of April, and nineteen people are on the waiting list.
## Plot sizes
| Kind | Size | Plots | Fee a year
| Small | 40 sq ft | 22 | $50
| Standard | 100 sq ft | 27 | $90
| Family | 180 sq ft | 9 | $125
| Raised bed | 64 sq ft | 6 | $90
## Volunteers
Members gave 1,340 hours this year: on Saturday workdays, at the market, with the compost team and in the youth program.
## Compost
Three new bays turned eleven tons of cuttings and kitchen scraps into soil.""",
        """# 3. Seasonal Planting Calendar
After two years of notes we have written our own planting calendar. It is built on our members’ experience, and its dates are only a guide: watch the forecast, and ask the garden coordinator.
| Season | Months | Sow | Transplant
| Fall | September to November | Carrots, beets, peas | Cabbage, broccoli, lettuce
| Winter | December to February | Radishes, green onions | Strawberries, chard
| Spring | March to May | Bush beans, corn, squash | Tomatoes, peppers, eggplant
| Summer | June to August | Okra, black-eyed peas | Sweet potatoes, basil
## Tips for a hot summer
Water before eight in the morning. Mulch three inches deep. Pick often, and leave the lower leaves on.""",
        """# 4. Budget and Financial Report
Fiscal year 2026 closed with a small surplus of $1,250, which goes into our capital repair fund.
## 4.1 Income
| Source | 2025 ($) | 2026 ($) | Change
| Membership fees | 4,280 | 5,190 | +21.3%
| Neighborhood grant | 3,250 | 3,250 | 0.0%
| Farmers’ market | 0 | 1,750 | New
| Donations | 1,160 | 1,390 | +19.8%
| Workshops | 740 | 1,050 | +41.9%
| <b>Total</b> | <b>9,430</b> | <b>12,630</b> | <b>+33.9%</b>
## 4.2 Expenses
| Purpose | 2025 ($) | 2026 ($) | Change
| Water | 2,910 | 3,120 | +7.2%
| Drip irrigation | 0 | 4,300 | New
| Soil and seeds | 2,050 | 2,240 | +9.3%
| Tools and repairs | 1,480 | 1,720 | +16.2%""",
        """# 5. Garden Rules
Keep your plot and the path beside it tended. A plot left alone for six weeks goes to the next person on the waiting list.
Garden without chemical pesticides or fertilizers.
Water only before 9 a.m. or after 6 p.m., and close the tap behind you.
Return shared tools clean, and to the same hook.
Pick only what is yours, or what is marked as shared.
> The last one out locks the gate.""",
        """# 6. Frequently Asked Questions
<b>How do I get a plot?</b> Fill in the application on our table at the Saturday market. The wait is about a year.
<b>Can I bring my dog?</b> Yes, on a leash, and not into the beds.
<b>What if I am away in summer?</b> Tell the coordinator. The watering team looks after up to ten plots a week.
<b>May I sell what I grow?</b> At our own market, yes. Half of the table fee goes to the garden.""",
        """# 7. Work Plan for 2027
| What | When | Who
| Mend the east fence | February | Saturday crew
| Two wheelchair-height beds | March | Build team
| Second rain tank | April | Water team
| Seed library | May | Youth program
| Repaint the shed | September | Everyone
The plan is a draft until the spring meeting on the first Sunday of March.""",
        """# Appendix: Contacts
| Role | Name | Phone | Email
| Chair | Juniper Vale | 555-0101 | chair@pomegranate.example
| Treasurer | Ash Marlow | 555-0102 | treasurer@pomegranate.example
| Garden coordinator | Wren Holloway | 555-0103 | garden@pomegranate.example
| Association office | | 555-0100 | office@pomegranate.example
The association office is open Monday through Thursday, 4 to 7 p.m., in the green shed by the back gate.""",
    ],
}

LANGUAGES = {
    "zh-CN": {
        "file": "2026年度报告",
        "fonts": ("msyh.ttc", "msyhbd.ttc"),
        "name": "石榴社区花园",
        "title": "2026年度报告",
        "about": "种植季、预算、新地块，以及来年的计划",
        "contents": "目录",
        "chart": "每月用水量（立方米）",
        "months": "1月 2月 3月 4月 5月 6月 7月 8月 9月",
        "pages": [
            """# 主席致辞
各位朋友、各位园友：
今年是名副其实的成长之年。我们在东侧新开了十二块地，装好了滴灌系统，还办起了第一个小型农夫市集。感谢每一位志愿者。""",
            """# 1. 本季回顾
种植季于三月七日开始，我们沿北侧围栏种下八棵石榴树苗，一直持续到九月底收获南瓜。花园共有 <b>64</b> 块个人地块和 5 块公共菜地，由 <b>112</b> 位会员照料。
## 1.1 天气与浇水
春天比往年温和湿润，夏天却是有记录以来最热的。新的滴灌系统于五月和六月安装，为接入的地块节省了大约三成用水。系统每天运行两次，三个土壤湿度传感器会避免给已经湿润的土地浇水。
~
## 1.2 主要作物
下一页列出在公用秤上称过的收成。许多园友并不称重，因此数字主要反映公共菜地。""",
            "# 2. 地块与会员\n四月中旬，所有地块都已分配完毕，还有十九人在等候。\n## 地块大小\n## 志愿者\n## 堆肥",
            "# 3. 四季种植日历\n经过两年的记录，我们写出了自己的种植日历。\n## 炎夏小贴士",
            "# 4. 预算与财务报告\n2026年度略有结余，将存入维修基金。\n## 4.1 收入\n## 4.2 支出",
            "# 5. 花园守则\n请照料好自己的地块和旁边的小路。",
            "# 6. 2027年工作计划\n春季会议之前，计划仍是草案。",
        ],
    },
    "ja": {
        "file": "2026年度 年次報告",
        "fonts": ("YuGothM.ttc", "YuGothB.ttc"),
        "name": "ざくろコミュニティガーデン",
        "title": "2026年度 年次報告",
        "about": "今季の栽培、予算、新しい区画、そして来年の計画",
        "contents": "目次",
        "chart": "月ごとの水の使用量（立方メートル）",
        "months": "1月 2月 3月 4月 5月 6月 7月 8月 9月",
        "pages": [
            """# 会長あいさつ
菜園の仲間の皆さんへ
今年は文字どおり成長の一年でした。東側に十二の区画を新しく開き、点滴かんがいの設置を終え、初めての小さな朝市も開きました。ボランティアの皆さんに心から感謝します。""",
            """# 1. 今季のふり返り
今季は三月七日に始まり、北側の柵に沿ってざくろの若木を八本植えました。九月末のかぼちゃの収穫まで続き、<b>64</b> の個人区画と 5 つの共同の畑を <b>112</b> 人の会員が世話しました。
## 1.1 天気と水やり
春は例年より穏やかで雨も多かったのですが、夏は記録を始めてから最も暑くなりました。五月と六月に設置した点滴かんがいは、つないだ区画の水の使用量をおよそ三割減らしました。一日に二回動き、三つの土壌水分センサーが、すでに湿った土への水やりを止めます。
~
## 1.2 主な作物
次のページに、共用のはかりで量った収穫を載せます。量らない会員も多いため、数字は主に共同の畑のものです。""",
            "# 2. 区画と会員\n四月の半ばにはすべての区画が埋まり、十九人が順番を待っています。\n## 区画の広さ\n## ボランティア\n## 堆肥",
            "# 3. 季節の植え付け暦\n二年分の記録から、私たち自身の植え付け暦を作りました。\n## 暑い夏のために",
            "# 4. 予算と会計報告\n2026年度はわずかな黒字となり、修繕の積立金に入れます。\n## 4.1 収入\n## 4.2 支出",
            "# 5. 菜園のきまり\n自分の区画と、その横の通路を手入れしてください。",
            "# 6. 2027年の作業計画\n春の総会までは案です。",
        ],
    },
    "ru": {
        "file": "Годовой отчёт 2026",
        "fonts": ("NotoSerif-Regular.ttf", "segoeuib.ttf"),
        "name": "Общественный сад «Гранат»",
        "title": "Годовой отчёт 2026",
        "about": "Сезон, бюджет, новые участки и наши планы на следующий год",
        "contents": "Содержание",
        "chart": "Расход воды по месяцам, кубометры",
        "months": "янв фев мар апр май июн июл авг сен",
        "pages": [
            """# Письмо председателя
Дорогие друзья и садоводы!
Этот год был годом роста в самом прямом смысле. Мы открыли двенадцать новых участков на восточной стороне, закончили капельный полив и провели первую небольшую ярмарку. Спасибо всем, кто помогал.""",
            """# 1. Итоги сезона
Сезон начался 7 марта, когда мы посадили восемь молодых гранатовых деревьев вдоль северного забора, и продолжался до сбора тыкв в конце сентября. Всего в саду было <b>64</b> личных участка и 5 общих грядок, за которыми ухаживали <b>112</b> человек.
## 1.1 Погода и полив
Весна была мягче и дождливее обычного, зато лето оказалось самым жарким за всё время наблюдений. Новый капельный полив, установленный в мае и июне, сократил расход воды примерно на 30% на подключённых участках. Он работает два раза в день, а три датчика влажности не дают поливать уже влажную землю.
~
## 1.2 Основные культуры
На следующей странице приведён урожай, взвешенный на общих весах. Многие не взвешивают то, что собрали, поэтому цифры относятся в основном к общим грядкам.""",
            "# 2. Участки и участники\nК середине апреля все участки были заняты, и девятнадцать человек ждут своей очереди.\n## Размеры участков\n## Волонтёры\n## Компост",
            "# 3. Календарь посадок\nПосле двух лет записей мы составили собственный календарь посадок.\n## Советы на жаркое лето",
            "# 4. Бюджет и финансы\nГод закончился с небольшим остатком, который пойдёт на ремонт.\n## 4.1 Доходы\n## 4.2 Расходы",
            "# 5. Правила сада\nУхаживайте за своим участком и дорожкой рядом с ним.",
            "# 6. План работ на 2027 год\nДо весеннего собрания это проект.",
        ],
    },
    "ar": {
        "file": "التقرير السنوي 2026",
        "fonts": ("NotoNaskhArabic-Regular.ttf", "NotoNaskhArabic-Bold.ttf"),
        "name": "حديقة الرمان المجتمعية",
        "title": "التقرير السنوي 2026",
        "about": "موسم الزراعة والميزانية والقطع الجديدة وخطتنا للعام المقبل",
        "contents": "المحتويات",
        "chart": "استهلاك المياه شهريًا بالمتر المكعب",
        "months": "يناير فبراير مارس أبريل مايو يونيو يوليو أغسطس سبتمبر",
        "pages": [
            """# رسالة من الرئيس
أيها الأصدقاء والبستانيون الأعزاء،
كان هذا العام عام نمو بالمعنى الحرفي للكلمة. افتتحنا اثنتي عشرة قطعة جديدة في الجهة الشرقية، وأنهينا تركيب الري بالتنقيط، وأقمنا أول سوق صغيرة للمزارعين. شكرًا لكل المتطوعين.""",
            """# 1. الموسم في سطور
بدأ الموسم في السابع من مارس حين زرعنا ثماني أشجار رمان صغيرة على طول السياج الشمالي، واستمر حتى حصاد القرع في نهاية سبتمبر. ضمت الحديقة <b>64</b> قطعة فردية و5 أحواض مشتركة يعتني بها <b>112</b> عضوًا.
## 1.1 الطقس والري
كان الربيع أكثر اعتدالًا ومطرًا من المعتاد، لكن الصيف كان الأشد حرارة منذ بدأنا التسجيل. وفر نظام الري بالتنقيط الجديد، الذي ركبناه في مايو ويونيو، نحو ثلاثين بالمئة من المياه في القطع الموصولة به. يعمل النظام مرتين في اليوم، وتمنع ثلاثة مجسات للرطوبة ري الأرض المبتلة.
~
## 1.2 المحاصيل الرئيسية
تعرض الصفحة التالية المحصول الذي وزناه على الميزان المشترك.""",
            "# 2. القطع والأعضاء\nشُغلت جميع القطع بحلول منتصف أبريل، وينتظر تسعة عشر شخصًا دورهم.\n## مساحات القطع\n## المتطوعون\n## السماد",
            "# 3. تقويم الزراعة الموسمي\nبعد عامين من التدوين كتبنا تقويمنا الخاص للزراعة.\n## نصائح لصيف حار",
            "# 4. الميزانية والتقرير المالي\nانتهى العام بفائض صغير يذهب إلى صندوق الصيانة.\n## 4.1 الإيرادات\n## 4.2 المصروفات",
            "# 5. قواعد الحديقة\nاعتنِ بقطعتك وبالممر المجاور لها.",
            "# 6. خطة العمل لعام 2027\nتبقى الخطة مسودة حتى اجتماع الربيع.",
        ],
    },
    "he": {
        "file": "דוח שנתי 2026",
        "fonts": ("NotoSerifHebrew-Regular.ttf", "NotoSansHebrew-Bold.ttf"),
        "name": "גינת הרימונים הקהילתית",
        "title": "דוח שנתי 2026",
        "about": "עונת הגידול, התקציב, החלקות החדשות והתוכנית לשנה הבאה",
        "contents": "תוכן העניינים",
        "chart": "צריכת המים בכל חודש, במטרים מעוקבים",
        "months": "ינואר פברואר מרץ אפריל מאי יוני יולי אוגוסט ספטמבר",
        "pages": [
            """# דבר היושב־ראש
חברות וחברים יקרים,
זו הייתה שנה של צמיחה במובן הפשוט ביותר. פתחנו שתים־עשרה חלקות חדשות בצד המזרחי, סיימנו להתקין השקיה בטפטוף וקיימנו שוק איכרים קטן ראשון. תודה לכל המתנדבים.""",
            """# 1. סיכום העונה
העונה נפתחה בשבעה במרץ, כשנטענו שמונה עצי רימון צעירים לאורך הגדר הצפונית, ונמשכה עד קטיף הדלעות בסוף ספטמבר. בסך הכול היו בגינה <b>64</b> חלקות אישיות ו־5 ערוגות משותפות, שטופחו בידי <b>112</b> חברים.
## 1.1 מזג האוויר וההשקיה
האביב היה מתון וגשום מהרגיל, אך הקיץ היה החם ביותר מאז שהתחלנו לרשום. מערכת הטפטוף החדשה, שהותקנה במאי וביוני, חסכה לפי הערכתנו כשלושים אחוזים מהמים בחלקות המחוברות אליה. היא פועלת פעמיים ביום, ושלושה חיישני לחות מונעים השקיה של אדמה רטובה.
~
## 1.2 הגידולים העיקריים
בעמוד הבא מופיע היבול שנשקל במאזניים המשותפים.""",
            "# 2. חלקות וחברים\nעד אמצע אפריל נתפסו כל החלקות, ותשעה־עשר אנשים ממתינים לתורם.\n## גודל החלקות\n## מתנדבים\n## קומפוסט",
            "# 3. לוח השתילה העונתי\nאחרי שנתיים של רישום כתבנו לוח שתילה משלנו.\n## עצות לקיץ חם",
            "# 4. תקציב ודוח כספי\nהשנה הסתיימה בעודף קטן, שיועבר לקרן התיקונים.\n## 4.1 הכנסות\n## 4.2 הוצאות",
            "# 5. כללי הגינה\nטפחו את החלקה שלכם ואת השביל שלצידה.",
            "# 6. תוכנית העבודה לשנת 2027\nעד אסיפת האביב התוכנית היא טיוטה.",
        ],
    },
}


def chart(words, font, right_to_left):
    """Bars for the water used each month, the three driest in red."""
    values = [21, 23, 36, 52, 65, 72, 58, 42, 30]
    image = Image.new("RGB", (1800, 640), "white")
    pen = ImageDraw.Draw(image)
    text = ImageFont.truetype(font, 34)
    for i, (value, month) in enumerate(zip(values, words["months"].split())):
        x = 40 + (8 - i if right_to_left else i) * 195
        top = 560 - value * 6.6
        pen.rectangle([x + 20, top, x + 140, 560], fill=RED if 3 < i < 7 else GREEN)
        pen.text((x + 80, top - 12), str(value), font=text, fill="#444444", anchor="ms")
        pen.text((x + 80, 574), month, font=text, fill="#444444", anchor="ma")
    pen.line([(40, 561), (1760, 561)], fill="#999999", width=3)
    data = BytesIO()
    image.save(data, "PNG")
    return data.getvalue()


def report(out, words, language):
    right_to_left = language in ("ar", "he")
    body, bold = words["fonts"]
    windows = Path("C:/Windows/Fonts")
    archive = fitz.Archive()
    archive.add((windows / body).read_bytes(), "body")
    archive.add((windows / bold).read_bytes(), "bold")
    archive.add(chart(words, str(windows / body), right_to_left), "chart.png")
    css = f"""
    @font-face {{ font-family: body; src: url(body) }}
    @font-face {{ font-family: body; font-weight: bold; src: url(bold) }}
    @font-face {{ font-family: head; src: url(bold) }}
    body {{ font-family: body; font-size: 11pt; line-height: 1.5; color: #222; text-align: left }}
    p {{ margin: 0 0 8pt }}
    h1 {{ font-family: head; font-weight: normal; font-size: 21pt; line-height: 1.25; color: {GREEN}; margin: 0 0 6pt }}
    h2 {{ font-family: head; font-weight: normal; font-size: 13pt; color: {RED}; margin: 12pt 0 4pt }}
    hr {{ color: {RED} }}
    .quote {{ color: {GREEN}; font-size: 12pt; margin: 10pt 14pt 14pt }}
    .note {{ font-size: 8.5pt; color: #777; text-align: center }}
    table {{ width: 100% }}
    td {{ padding: 5pt 24pt 5pt 7pt; text-align: left; font-size: 10pt; line-height: 1.3 }}
    .wide td {{ padding: 5pt 7pt }}
    tr.even td {{ background-color: {PAPER} }}
    tr.head td {{ background-color: {GREEN}; color: white; font-family: head }}
    .far {{ text-align: right }}
    """
    document = fitz.open()
    outline = []
    frame = A4 + (62, 62, -62, -60)

    def lay(page, html, where):
        if right_to_left:
            # Which also turns "left" into the side a line starts on.
            html = f'<div dir="rtl">{html}</div>'
        page.insert_htmlbox(where, html, css=css, archive=archive, scale_low=0.6)

    # The cover.
    cover = document.new_page(width=A4.width, height=A4.height)
    part = np.linspace(0, 1, 1200)[:, None, None] ** 1.6
    ground = np.array([41, 107, 61]) * (1 - part) + np.array([102, 41, 41]) * part
    ground = ground + np.random.default_rng(1).uniform(-0.5, 0.5, (1200, 200, 3))
    ground = Image.fromarray(np.clip(ground.round(), 0, 255).astype(np.uint8))
    data = BytesIO()
    ground.save(data, "PNG")
    cover.insert_image(cover.rect, stream=data.getvalue(), keep_proportion=False)
    white = f'<p style="color:white;font-size:12pt">{words["name"]}</p>'
    white += f'<p style="color:white;font-family:head;font-size:36pt;line-height:1.2">{words["title"]}</p>'
    white += f'<p style="color:#e4efe2;font-size:14pt">{words["about"]}</p>'
    lay(cover, white, fitz.Rect(70, 150, A4.width - 90, 420))
    center = fitz.Point(A4.width - 130 if right_to_left else 130, 560)
    for i in range(24):
        part = i / 24
        color = [a + (b - a) * part for a, b in zip((0.62, 0.12, 0.2), (0.95, 0.45, 0.45))]
        cover.draw_circle(center - (13 * part, 15 * part), 44 * (1 - part), color=None, fill=color)
    crown = [center + point for point in ((-14, -38), (-18, -60), (-6, -50), (0, -64), (6, -50), (18, -60), (14, -38))]
    cover.draw_polyline(crown, color=None, fill=(0.62, 0.12, 0.2), closePath=True)

    document.new_page(width=A4.width, height=A4.height)
    outline.append([1, words["contents"], 2])
    for number, source in enumerate(words["pages"], 3):
        page = document.new_page(width=A4.width, height=A4.height)
        html, row, table = "", 0, False
        for line in source.split("\n"):
            if table and not line.startswith("|"):
                html, table = html + "</table><p></p>", False
            if line.startswith("# "):
                html += f"<h1>{line[2:]}</h1><hr/>"
                outline.append([1, line[2:], number])
            elif line.startswith("## "):
                html += f"<h2>{line[3:]}</h2>"
                outline.append([2, line[3:], number])
            elif line.startswith("|"):
                if not table:
                    # Tables take the room their words need, so short ones get more.
                    wide = max(len(row) for row in source.split("\n") if row.startswith("|")) > 62
                    html, row, table = html + f'<table class="{"wide" if wide else ""}">', 0, True
                kind = "head" if row == 0 else "even" if row % 2 == 0 else "odd"
                cells = [cell.strip() for cell in line[1:].split(" |")]
                html += f'<tr class="{kind}">' + "".join(f"<td>{cell}</td>" for cell in cells) + "</tr>"
                row += 1
            elif line.startswith("> "):
                html += f'<p class="quote"><i>{line[2:]}</i></p>'
            elif line == "~":
                html += f'<p><img src="chart.png" width="460"/></p><p class="note">{words["chart"]}</p>'
            else:
                html += f"<p>{line}</p>"
        lay(page, html + ("</table>" if table else ""), frame)
        lay(page, f'<p class="note" style="text-align:left">{words["name"]}</p>', fitz.Rect(62, 30, 533, 50))
        lay(page, f'<p class="note">{number}</p>', fitz.Rect(62, 800, 533, 820))

    # The contents, once it is known what is where.
    contents = document[1]
    html = f'<h1>{words["contents"]}</h1><hr/>'
    lay(contents, html, frame)
    y = 118
    for level, text, number in outline[1:]:
        inset = 0 if level == 1 else 18
        size = 11.5 if level == 1 else 10
        ink = "#222" if level == 1 else "#666"
        box = fitz.Rect(62 + (0 if right_to_left else inset), y, 533 - (inset if right_to_left else 0), y + 20)
        lay(contents, f'<p style="font-size:{size}pt;color:{ink}">{text}</p>', box)
        lay(contents, f'<p class="far" style="font-size:{size}pt;color:{ink}">{number}</p>', box)
        contents.draw_line((62, y + 21), (533, y + 21), color=(0.88, 0.9, 0.87), width=0.6)
        contents.insert_link({"kind": fitz.LINK_GOTO, "from": box, "page": number - 1, "to": fitz.Point(0, 0)})
        y += 25
    document.set_toc(outline)
    document.set_metadata(
        {
            "title": f'{words["title"]}, {words["name"]}',
            "author": words["name"],
            "subject": words["about"],
            "keywords": "community garden, annual report, budget, irrigation, compost" if language == "en" else "",
            "creator": "Garden report editor",
            "producer": "",
            "creationDate": "D:20261005100000Z",
            "modDate": "D:20261005100000Z",
        }
    )
    document.subset_fonts()
    document.save(out / f'{words["file"]}.pdf', garbage=4, deflate=True)
    return document


def redactions(document, path):
    """The same report, with three people's phones and addresses marked."""
    page = document[len(document) - 1]
    for word in page.get_text("words", flags=fitz.TEXT_PRESERVE_WHITESPACE):
        text = word[4]
        private = "@" in text or "555-01" in text
        if private and "office" not in text and not text.endswith("0100"):
            area = fitz.Rect(word[:4]) + (-2, 0, 2, 0)
            page.add_redact_annot(area, fill=(0, 0, 0), cross_out=False)
    document.save(path)


def signature():
    """A name in a hand's script, in blue ink on nothing."""
    image = Image.new("RGBA", (760, 170), (0, 0, 0, 0))
    font = ImageFont.truetype(str(FONTS / "DancingScript.ttf"), 112)
    ImageDraw.Draw(image).text((20, 10), "Jordan Example", font=font, fill=(24, 60, 170, 255))
    data = BytesIO()
    image.save(data, "PNG")
    return data.getvalue()


def form(path, marked):
    """An application for a garden plot, filled in; `marked` also marks it up."""
    document = fitz.open()
    page = document.new_page(width=612, height=792)
    green, red, ink, gray = (0.18, 0.42, 0.23), (0.63, 0.17, 0.24), (0.15, 0.15, 0.15), (0.45, 0.45, 0.45)
    page.draw_rect(fitz.Rect(0, 0, 612, 92), color=None, fill=green)
    page.insert_text((54, 42), "Pomegranate Community Garden", fontsize=11, color=(0.85, 0.93, 0.85))
    page.insert_text((54, 68), "Garden Plot Application 2027", fontsize=22, fontname="hebo", color=(1, 1, 1))
    page.draw_circle((540, 46), 18, color=None, fill=(0.8, 0.25, 0.3))

    def label(x, y, text, size=9, color=ink, font="helv"):
        page.insert_text((x, y), text, fontsize=size, color=color, fontname=font)

    def field(name, kind, rect, value):
        widget = fitz.Widget()
        widget.field_name, widget.field_type, widget.rect = name, kind, fitz.Rect(rect)
        widget.border_color, widget.fill_color = (0.6, 0.66, 0.75), (0.93, 0.95, 0.99)
        widget.border_width, widget.text_fontsize = 0.6, 9.5
        widget.field_value = value
        page.add_widget(widget)

    def heading(y, text):
        label(54, y, text, 12, red, "hebo")
        page.draw_line((54, y + 6), (558, y + 6), color=(0.85, 0.85, 0.85), width=0.6)

    text, check = fitz.PDF_WIDGET_TYPE_TEXT, fitz.PDF_WIDGET_TYPE_CHECKBOX
    heading(118, "1. About you")
    for name, x, y, width, value in (
        ("Name", 54, 136, 240, "Jordan Example"),
        ("Phone", 318, 136, 240, "555-0142"),
        ("Address", 54, 174, 240, "14 Orchard Lane"),
        ("Email", 318, 174, 240, "jordan@example.org"),
    ):
        label(x, y + 6, name, 8, gray)
        field(name, text, (x, y + 10, x + width, y + 28), value)

    heading(234, "2. Your plot")
    for name, note, x, y, on in (
        ("Small, 40 sq ft", "$50 a year", 54, 252, False),
        ("Standard, 100 sq ft", "$90 a year", 318, 252, False),
        ("Family, 180 sq ft", "$125 a year", 54, 282, True),
        ("Raised bed, 64 sq ft", "$90 a year, wheelchair accessible", 318, 282, False),
    ):
        field(name, check, (x, y, x + 12, y + 12), on)
        label(x + 18, y + 10, name)
        label(x + 18, y + 20, note, 7.5, gray)
    label(54, 322, "What would you like to grow?", 8, gray)
    field("Crops", text, (54, 328, 558, 360), "Tomatoes, peppers and basil, and a row of sunflowers with our kids.")

    heading(388, "3. Helping out")
    label(54, 408, "Every member gives 8 hours a season. Where would you like to help?")
    for name, x, on in (
        ("Saturday workdays", 54, True),
        ("Farmers’ market", 190, False),
        ("Compost team", 318, False),
        ("Youth program", 440, True),
    ):
        field(name, check, (x, 418, x + 12, 430), on)
        page.insert_htmlbox(fitz.Rect(x + 16, 415, x + 130, 433), f'<p style="font:9pt sans-serif;margin:0">{name}</p>')

    heading(460, "4. Agreement")
    for y, line in (
        (480, "I will keep my plot and the path beside it tended, garden without chemical pesticides or"),
        (492, "fertilizers, water only before 9 a.m. or after 6 p.m., and return shared tools clean. I understand"),
        (504, "that a plot left untended for six weeks may be offered to the next person on the waiting list."),
    ):
        label(54, y, line)
    field("Agree", check, (54, 514, 66, 526), True)
    label(72, 524, "I have read and agree to the garden rules.")
    page.draw_line((54, 582), (330, 582), color=ink, width=0.7)
    label(54, 592, "Applicant signature", 7.5, gray)
    field("Date", text, (372, 564, 520, 582), "October 5, 2026")
    label(372, 595, "Date", 7.5, gray)
    page.draw_rect(fitz.Rect(54, 612, 558, 660), color=(0.8, 0.8, 0.78), fill=(0.97, 0.97, 0.95), width=0.6)
    label(64, 628, "OFFICE USE ONLY", 8, gray, "hebo")
    label(64, 646, "Received __________     Plot no. ________     Fee paid ________     Keys issued ________", 8, gray)

    page.add_stamp_annot(fitz.Rect(70, 532, 270, 577), stamp=signature()).update()
    if marked:
        phrase = page.search_for("garden without chemical pesticides or")[0]
        page.add_highlight_annot(phrase).update()
        oval = page.add_circle_annot(fitz.Rect(44, 274, 162, 308))
        oval.set_colors(stroke=(0.86, 0.16, 0.2))
        oval.set_border(width=2)
        oval.update()
        box = page.add_rect_annot(fitz.Rect(367, 560, 525, 585))
        box.set_colors(stroke=(0.17, 0.44, 0.88))
        box.set_border(width=1.6)
        box.update()
        page.add_freetext_annot(
            fitz.Rect(300, 512, 520, 532), "A plot near the water tap, please", fontsize=12, text_color=(0.17, 0.44, 0.88)
        ).update()
        page.add_text_annot((470, 300), "Could our plot be next to the shed? Our kids know the way.", icon="Note").update()
    document.save(path, garbage=4, deflate=True)


def moonrise(path):
    """Hills under a full moon at dusk, with what a camera would write."""
    width, height = 2000, 1250
    y, x = np.mgrid[0:height, 0:width].astype(np.float32)
    down = y / height
    stops = [0, 0.3, 0.55, 0.75]
    colors = [(24, 42, 96), (66, 82, 148), (150, 118, 168), (240, 170, 150)]
    picture = np.stack([np.interp(down, stops, [c[i] for c in colors]) for i in range(3)], -1)
    away = np.hypot(x - 1400, y - 330)
    picture += np.exp(-((away / 330) ** 2))[..., None] * np.array([70, 58, 34])
    disc = np.clip(98 - away, 0, 1)[..., None]
    seas = 1 - 0.09 * (np.sin(x / 23 + np.sin(y / 31) * 2) * np.sin(y / 27 + 1) > 0.35)
    seas = np.asarray(Image.fromarray((seas * 255).astype(np.uint8)).resize((250, 156)).resize((width, height)))
    picture = picture * (1 - disc) + disc * np.array([255, 238, 200]) * (seas / 255)[..., None]
    generator = np.random.default_rng(3)
    for base, tall, color in (
        (0.62, 0.11, (112, 98, 150)),
        (0.72, 0.11, (70, 72, 124)),
        (0.82, 0.10, (38, 50, 92)),
        (0.92, 0.09, (16, 26, 52)),
    ):
        ridge = np.zeros(width)
        for wave in range(1, 26):
            ridge += np.sin(np.linspace(0, wave * 5.2, width) + generator.uniform(0, 6.3)) / wave**1.25
        top = height * (base - tall * ridge / 2.6)
        edge = np.clip(y - top + 0.5, 0, 1)[..., None]
        mist = 0.4 * np.clip((y - top) / 260, 0, 1)[..., None]
        picture = picture * (1 - edge) + edge * (np.array(color) * (1 - mist) + np.array([150, 120, 160]) * mist)
    picture += generator.normal(0, 1.8, (height, width, 1))
    image = Image.fromarray(np.clip(picture, 0, 255).astype(np.uint8))
    exif = Image.Exif()
    exif[0x010F], exif[0x0110], exif[0x0131] = "Example", "Field Camera 1", "Field Camera 1 Ver. 1.2"
    exif[0x0132] = "2026:09:14 19:42:10"
    details = exif.get_ifd(0x8769)
    details.update({0x829A: IFDRational(1, 60), 0x829D: IFDRational(56, 10), 0x8827: 800, 0x920A: IFDRational(33), 0xA434: "Example 33 mm f/1.4"})
    details[0x9003] = "2026:09:14 19:42:10"
    exif.get_ifd(0x8825).update({1: "N", 2: (44.0, 30.0, 0.0), 3: "W", 4: (114.0, 45.0, 0.0)})
    image.save(path, quality=92, exif=exif)


PLAN = """# Spring planting plan

Pomegranate Community Garden, plots 12 to 18. The beds go in over three weekends in April. Bring gloves; the shed has trowels, twine and the long hose.

## Before planting

- [x] Turn the compost in bays 1 and 2
- [x] Test the soil in the north beds
- [ ] Mend the latch on the east gate
- [ ] Order seed potatoes from [the seed list](https://example.com/seeds)

## Beds

| Bed | Crop | Sow by | Notes |
|---|---|---|---|
| 12 | Peas | April 4 | Netting on the north side |
| 13 | Carrots | April 11 | Thin to 5 cm |
| 14 | Potatoes | April 18 | Earth up in May |
| 15 | Lettuce | April 18 | Shade cloth after noon |
| 16 | Beans | April 25 | Canes from the shed |
| 17 | Herbs | May 2 | Mint in its own pot |

![Plots 12 to 18, with the shed and the east gate](plots.png)

## Watering

> Water at the roots, early in the morning, and skip a day after rain.

The drip timer in the shed runs the north beds; its settings are in `watering.toml`. Hand water the lettuce on hot afternoons.
"""

TIMER = """# Drip timer for the north beds, Pomegranate Community Garden.
# Times are local. The timer skips a day after 5 mm of rain,
# and the shed's tap must stay open from April to October.

[timer]
name = "North beds"
rain-skip-mm = 5
season = ["april", "october"]
flush-minutes = 2

[[zone]]
name = "Peas and carrots"
beds = [12, 13]
start = "05:30"
minutes = 20
days = ["mon", "wed", "fri"]

[[zone]]
name = "Potatoes"
beds = [14]
start = "05:50"
minutes = 25
days = ["tue", "sat"]

[[zone]]
name = "Lettuce"
beds = [15]
start = "06:15"
minutes = 10
days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
"""


def plots(path):
    image = Image.new("RGB", (1500, 420), "#f4eedd")
    pen = ImageDraw.Draw(image)
    font = ImageFont.truetype(str(FONTS / "PatrickHand-Regular.ttf"), 60)
    for i in range(7):
        x = 60 + i * 172
        pen.rounded_rectangle([x, 60, x + 146, 360], 18, fill=("#a9cf96", "#93bf80")[i % 2], outline="#5a8a4a", width=4)
        pen.text((x + 73, 210), str(12 + i), font=font, fill="#2f5a2a", anchor="mm")
    pen.rounded_rectangle([1280, 60, 1440, 220], 10, fill="#b98a5c", outline="#7d5733", width=4)
    pen.text((1360, 140), "shed", font=font, fill="white", anchor="mm")
    pen.line([(1300, 360), (1420, 360)], fill="#7d5733", width=12)
    pen.text((1360, 310), "gate", font=font, fill="#7d5733", anchor="mm")
    image.save(path)


def main():
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    document = report(out, ENGLISH, "en")
    redactions(document, out / "Report to share.pdf")
    for language, words in LANGUAGES.items():
        report(out, words, language)
    form(out / "Garden plot application.pdf", False)
    form(out / "Marked application.pdf", True)
    moonrise(out / "moonrise.jpg")
    plots(out / "plots.png")
    (out / "Spring planting plan.md").write_text(PLAN, encoding="utf-8")
    (out / "watering.toml").write_text(TIMER, encoding="utf-8")


if __name__ == "__main__":
    main()
