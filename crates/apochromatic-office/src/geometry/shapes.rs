//! Presets that are easier to build by a function than to write out:
//! gears, action buttons, the curved arrows and the curved ribbons, plus
//! the hand written ones that need more than a few lines.
//!
//! Where ECMA-376's own formulas could not be followed, the outline is
//! drawn from the shape's description and measured against the reference
//! rendering; those shapes say so in their comments.

use std::fmt::Write as _;

/// The shapes written out by hand, in the notation of `presets.rs`.
pub const HAND: &str = r"
nonIsoscelesTrapezoid
a adj1 25000
a adj2 25000
g maxAdj */ 50000 w ss a1 pin 0 adj1 maxAdj a2 pin 0 adj2 maxAdj x2 */ ss a1 100000 x3 */ ss a2 100000 x4 +- r 0 x3 il */ wd3 a1 maxAdj ir0 */ wd3 a2 maxAdj ir +- r 0 ir0 big max a1 a2 it */ hd3 big maxAdj
t il it ir b
p
M l b L x2 t L x4 t L r b Z

irregularSeal1
g il */ w 4680 21600 it */ h 6370 21600 ir */ w 17040 21600 ib */ h 14580 21600
t il it ir ib
p w=21600 h=21600
M 10800 5800 L 14522 0 L 14155 5325 L 18380 4457 L 16702 7315 L 21097 8137 L 17607 10475 L 21600 13290 L 16837 12942 L 18145 18095 L 14020 14457 L 13247 19737 L 10532 14935 L 8485 21600 L 7715 15627 L 4762 17617 L 5667 13937 L 135 14587 L 3722 11775 L 0 8615 L 4627 7617 L 370 2295 L 7312 6320 L 8352 2295 Z

irregularSeal2
g il */ w 7000 21600 it */ h 7500 21600 ir */ w 15000 21600 ib */ h 14500 21600
t il it ir ib
p w=21600 h=21600
M 11462 4342 L 14790 0 L 14525 5777 L 18007 3172 L 16380 6532 L 21600 6645 L 16985 9402 L 18270 11290 L 16380 12310 L 18877 15632 L 14640 14350 L 14942 17370 L 12180 15935 L 11612 18842 L 9872 17370 L 8700 19712 L 7527 18125 L 4917 21600 L 4805 18240 L 1285 17825 L 3330 15370 L 0 12877 L 3935 11592 L 1172 8270 L 5372 7817 L 4502 3625 L 8550 6382 L 9722 1887 Z

verticalScroll
a adj 12500
g a pin 0 adj 25000 ch */ ss a 100000 ch2 */ ch 1 2 ch4 */ ch 1 4 x1 +- r 0 ch x4 +- x1 0 ch2 y1 +- b 0 ch y2 +- b 0 ch2 cl +- ch ch2 0 cr +- r 0 ch2 ty +- y2 0 ch4
t ch ch x1 y1
p
M ch ch2 L x1 ch2 L x1 y2 A ch2 ch2 0 cd4 L ch b Z
p
M cl t L cr t A ch2 ch2 3cd4 cd2 L cl ch A ch2 ch2 cd4 cd2 Z
p dl
M ch ch2 A ch2 ch2 cd2 cd2 A ch2 ch2 0 cd2 Z
p n
M cl ch4 A ch4 ch4 3cd4 3cd4
p dl
M 0 y2 A ch2 ch2 cd2 cd2 A ch2 ch2 0 cd2 Z
p n
M ch2 ty A ch4 ch4 3cd4 3cd4

horizontalScroll
a adj 12500
g a pin 0 adj 25000 ch */ ss a 100000 ch2 */ ch 1 2 ch4 */ ch 1 4 x1 +- r 0 ch y1 +- b 0 ch x2 +- r 0 ch2 y4 +- y1 0 ch2 cl +- ch ch2 0 cb +- b 0 ch2 sy +- cl 0 ch4
t ch ch x1 y1
p
M ch2 ch L r ch L r y4 A ch2 ch2 0 cd4 L ch2 y1 Z
p
M 0 cl L 0 cb A ch2 ch2 cd2 -10800000 L ch cl A ch2 ch2 0 -10800000 Z
p dl
M 0 cl A ch2 ch2 cd2 cd2 A ch2 ch2 0 cd2 Z
p n
M ch2 sy A ch4 ch4 3cd4 3cd4
p dl
M x1 ch2 A ch2 ch2 cd2 cd2 A ch2 ch2 0 cd2 Z
p n
M x2 ch4 A ch4 ch4 3cd4 3cd4

cornerTabs
g s */ ss 1 10 x1 +- r 0 s y1 +- b 0 s
p
M l t L s t L l s Z M x1 t L r t L r s Z M l y1 L s b L l b Z M r y1 L r b L x1 b Z

squareTabs
g s */ ss 1 10 x1 +- r 0 s y1 +- b 0 s
p
M l t L s t L s s L l s Z M x1 t L r t L r s L x1 s Z M l y1 L s y1 L s b L l b Z M x1 y1 L r y1 L r b L x1 b Z

plaqueTabs
g s */ ss 1 10 x1 +- r 0 s y1 +- b 0 s
p
M l t L s t A s s 0 cd4 Z M r t L r s A s s cd4 cd4 Z M l b L l y1 A s s 3cd4 cd4 Z M r b L x1 b A s s cd2 cd4 Z

flowChartOfflineStorage
g il */ w 1 4 ir */ w 3 4
t il t ir vc
p w=10 h=10
M 0 0 L 10 0 L 5 10 Z
p n w=10 h=10
M 4 8 L 6 8

funnel
g d */ ss 1 20 rw2 +- wd2 0 d rh2 +- hd4 0 d t1 cos wd2 480000 t2 sin hd4 480000 da at2 t1 t2 da2 */ da 2 1 stAng1 +- cd2 0 da swAng1 +- cd2 da2 0 swAng3 +- cd2 0 da2 rw3 */ wd2 1 4 rh3 */ hd4 1 4 ct1 cos hd4 stAng1 st1 sin wd2 stAng1 m1 mod ct1 st1 0 n1 */ wd2 hd4 m1 dx1 cos n1 stAng1 dy1 sin n1 stAng1 x1 +- hc dx1 0 y1 +- hd4 dy1 0 ct3 cos rh3 da st3 sin rw3 da m3 mod ct3 st3 0 n3 */ rw3 rh3 m3 dx3 cos n3 da dy3 sin n3 da x3 +- hc dx3 0 vc3 +- b 0 rh3 y2 +- vc3 dy3 0 x2 +- wd2 0 rw2
g il */ w 3 10 it */ h 3 10 ir */ w 7 10 ib */ h 7 10
t il it ir ib
p
M x1 y1 A wd2 hd4 stAng1 swAng1 L x3 y2 A rw3 rh3 da swAng3 Z M x2 hd4 A rw2 rh2 cd2 -21600000 Z

swooshArrow
a adj1 25000
a adj2 16667
g a1 pin 1 adj1 75000 maxAdj2 */ 70000 w ss a2 pin 0 adj2 maxAdj2 ad1 */ h a1 100000 ad2 */ ss a2 100000 xB +- r 0 ad2 ad3 */ ad2 27 100 xW +- xB ad3 0 yW */ ad1 2 1 ad4 */ ad2 10 100 xN +- xB ad4 0 yN */ ad1 6 5 ty */ ad1 4 5 cx1 */ w 15 100 cy1 */ h 30 100 cx2 */ w 33 100 cy2 */ h 28 100
g il */ w 25 100 it */ h 25 100 ir +- xB 0 0 ib */ h 75 100
t il it ir ib
p
M l b Q cx1 cy1 xB t L r ty L xW yW L xN yN Q cx2 cy2 l b Z

leftRightRibbon
a adj1 50000
a adj2 50000
a adj3 16667
g a3 pin 0 adj3 33333 s */ h a3 100000 hh +- h 0 s a1 pin 0 adj1 100000 th0 */ h a1 100000 th min th0 hh hl0 */ ss adj2 100000 hl min hl0 wd2 yl */ hh 1 2 yr +- h 0 yl t2 */ th 1 2 ylt +- yl 0 t2 ylb +- yl t2 0 yrt +- yr 0 t2 yrb +- yr t2 0 ov */ ss 1 22 xs +- hc 0 ov xe +- hc ov 0 xh +- r 0 hl yd */ s 1 2 yda +- yrt 0 yd
g il +- l hl 0 ir +- r 0 hl
t il s ir hh
p
M l yl L hl t L hl ylt L xe ylt L xe ylb L hl ylb L hl hh Z
p
M r yr L xh h L xh yrb L xs yrb L xs yrt L xh yrt L xh s Z
p dl
M xs yda L xe yda L xe yrt L xs yrt Z

ribbon
a adj1 16667
a adj2 50000
g a1 pin 0 adj1 25000 a2 pin 25000 adj2 75000 d */ h a1 100000 dx2 */ w a2 200000 x2 +- hc 0 dx2 x9 +- hc dx2 0 x5 +- x2 wd8 0 x6 +- x9 0 wd8 y4 +- b 0 d ym */ y4 1 2 yf */ d 50 100 yg */ d 30 100 rn +- r 0 wd8
t x2 d x9 b
p
M l t L x5 t L x5 y4 L l y4 L wd8 ym Z M r t L x6 t L x6 y4 L r y4 L rn ym Z
p dl
M x2 yf L x5 yg L x5 d L x2 d Z M x9 yf L x6 yg L x6 d L x9 d Z
p
M x2 d L x9 d L x9 b L x2 b Z

ribbon2
a adj1 16667
a adj2 50000
g a1 pin 0 adj1 25000 a2 pin 25000 adj2 75000 d */ h a1 100000 dx2 */ w a2 200000 x2 +- hc 0 dx2 x9 +- hc dx2 0 x5 +- x2 wd8 0 x6 +- x9 0 wd8 y4 +- b 0 d ymm +- d b 0 ym */ ymm 1 2 yf0 */ d 50 100 yg0 */ d 30 100 yf +- b 0 yf0 yg +- b 0 yg0 rn +- r 0 wd8
t x2 t x9 y4
p
M l d L x5 d L x5 b L l b L wd8 ym Z M r d L x6 d L x6 b L r b L rn ym Z
p dl
M x2 yf L x5 yg L x5 y4 L x2 y4 Z M x9 yf L x6 yg L x6 y4 L x9 y4 Z
p
M x2 t L x9 t L x9 y4 L x2 y4 Z

noSmoking
a adj 18750
g a pin 0 adj 50000 dr */ ss a 100000 iwd2 +- wd2 0 dr ihd2 +- hd2 0 dr idx cos wd2 2700000 idy sin hd2 2700000 il +- hc 0 idx it +- vc 0 idy ir +- hc idx 0 ib +- vc idy 0
g beta at2 w h ct cos ihd2 beta st sin iwd2 beta m mod ct st 0 n */ iwd2 ihd2 m drd2 */ dr 1 2 dang at2 n drd2 dang2 */ dang 2 1 swm +- dang2 0 10800000 gA +- beta 0 dang gB +- gA cd2 0
g sA sin iwd2 gA cA cos ihd2 gA dxA cat2 iwd2 cA sA dyA sat2 ihd2 cA sA xA +- hc dxA 0 yA +- vc dyA 0 sB sin iwd2 gB cB cos ihd2 gB dxB cat2 iwd2 cB sB dyB sat2 ihd2 cB sB xB +- hc dxB 0 yB +- vc dyB 0
t il it ir ib
p
M l vc A wd2 hd2 cd2 cd4 A wd2 hd2 3cd4 cd4 A wd2 hd2 0 cd4 A wd2 hd2 cd4 cd4 Z M xA yA A iwd2 ihd2 gA swm Z M xB yB A iwd2 ihd2 gB swm Z

leftCircularArrow
a adj1 12500
a adj2 -1142319
a adj3 1142319
a adj4 10800000
a adj5 12500
g a5 pin 0 adj5 25000 maxAdj1 */ a5 2 1 a1 pin 0 adj1 maxAdj1 enAng pin 1 adj3 21599999 stAng pin 0 adj4 21599999 th */ ss a1 100000 ah */ ss a5 100000 th2 */ th 1 2 rwm +- wd2 0 ah rhm +- hd2 0 ah rwo +- rwm th2 0 rho +- rhm th2 0 rwi +- rwm 0 th2 rhi +- rhm 0 th2 rwh1 +- rwm ah 0 rhh1 +- rhm ah 0 rwh2 +- rwm 0 ah rhh2 +- rhm 0 ah sw1 +- enAng 0 stAng sw2 +- sw1 0 21600000 swAng ?: sw1 sw2 sw1 iswAng +- 0 0 swAng tipAng +- enAng adj2 0
g sw_s sin rwo stAng sh_s cos rho stAng sdx cat2 rwo sh_s sw_s sdy sat2 rho sh_s sw_s sx +- hc sdx 0 sy +- vc sdy 0
g sw_a sin rwh1 enAng sh_a cos rhh1 enAng adx cat2 rwh1 sh_a sw_a ady sat2 rhh1 sh_a sw_a ax +- hc adx 0 ay +- vc ady 0
g sw_t sin rwm tipAng sh_t cos rhm tipAng tdx cat2 rwm sh_t sw_t tdy sat2 rhm sh_t sw_t tx +- hc tdx 0 ty +- vc tdy 0
g sw_b sin rwh2 enAng sh_b cos rhh2 enAng bdx cat2 rwh2 sh_b sw_b bdy sat2 rhh2 sh_b sw_b bx +- hc bdx 0 by +- vc bdy 0
g sw_i sin rwi enAng sh_i cos rhi enAng idx cat2 rwi sh_i sw_i idy sat2 rhi sh_i sw_i ix +- hc idx 0 iy +- vc idy 0
t l t r b
p
M sx sy A rwo rho stAng swAng L ax ay L tx ty L bx by L ix iy A rwi rhi enAng iswAng Z

leftRightCircularArrow
a adj1 12500
a adj2 1142319
a adj3 20457681
a adj4 11942319
a adj5 12500
g a5 pin 0 adj5 25000 maxAdj1 */ a5 2 1 a1 pin 0 adj1 maxAdj1 enAng pin 1 adj3 21599999 stAng pin 0 adj4 21599999 th */ ss a1 100000 ah */ ss a5 100000 th2 */ th 1 2 rwm +- wd2 0 ah rhm +- hd2 0 ah rwo +- rwm th2 0 rho +- rhm th2 0 rwi +- rwm 0 th2 rhi +- rhm 0 th2 rwh1 +- rwm ah 0 rhh1 +- rhm ah 0 rwh2 +- rwm 0 ah rhh2 +- rhm 0 ah sw1 +- enAng 0 stAng sw2 +- sw1 21600000 0 swAng ?: sw1 sw1 sw2 iswAng +- 0 0 swAng tipE +- enAng adj2 0 tipS +- stAng 0 adj2
g e1 sin rwo enAng e2 cos rho enAng e3 cat2 rwo e2 e1 e4 sat2 rho e2 e1 eox +- hc e3 0 eoy +- vc e4 0
g e5 sin rwh1 enAng e6 cos rhh1 enAng e7 cat2 rwh1 e6 e5 e8 sat2 rhh1 e6 e5 ewx +- hc e7 0 ewy +- vc e8 0
g e9 sin rwm tipE ea cos rhm tipE eb cat2 rwm ea e9 ec sat2 rhm ea e9 etx +- hc eb 0 ety +- vc ec 0
g f1 sin rwh2 enAng f2 cos rhh2 enAng f3 cat2 rwh2 f2 f1 f4 sat2 rhh2 f2 f1 evx +- hc f3 0 evy +- vc f4 0
g f5 sin rwi enAng f6 cos rhi enAng f7 cat2 rwi f6 f5 f8 sat2 rhi f6 f5 eix +- hc f7 0 eiy +- vc f8 0
g s1 sin rwo stAng s2 cos rho stAng s3 cat2 rwo s2 s1 s4 sat2 rho s2 s1 sox +- hc s3 0 soy +- vc s4 0
g s5 sin rwh1 stAng s6 cos rhh1 stAng s7 cat2 rwh1 s6 s5 s8 sat2 rhh1 s6 s5 swx +- hc s7 0 swy +- vc s8 0
g s9 sin rwm tipS sa cos rhm tipS sb cat2 rwm sa s9 sc sat2 rhm sa s9 stx +- hc sb 0 sty +- vc sc 0
g sd sin rwh2 stAng se cos rhh2 stAng sf cat2 rwh2 se sd sg sat2 rhh2 se sd svx +- hc sf 0 svy +- vc sg 0
g sh sin rwi stAng si cos rhi stAng sj cat2 rwi si sh sk sat2 rhi si sh six +- hc sj 0 siy +- vc sk 0
t l t r b
p
M stx sty L swx swy L sox soy A rwo rho stAng swAng L ewx ewy L etx ety L evx evy L eix eiy A rwi rhi enAng iswAng L svx svy Z
";

/// A gear: `teeth` square teeth round an ellipse. The tooth height is the
/// first adjustment and the tooth width the second, as in Office; the
/// angles of the teeth follow the reference rendering.
pub fn gear(name: &str, teeth: u32, height: i64, width: i64, width_max: i64) -> String {
    let mut text = format!("{name}\na adj1 {height}\na adj2 {width}\n");
    let _ = writeln!(
        text,
        "g a1 pin 0 adj1 20000 a2 pin 0 adj2 {width_max} a1x2 */ a1 2 1 rn +- 100000 0 a1x2 \
         rrx */ wd2 rn 100000 rry */ hd2 rn 100000 sq sqrt a2 dt */ sq 10620 1 dr */ dt 135 100"
    );
    for k in 0..teeth {
        let phi = ((270.0 + 360.0 * f64::from(k) / f64::from(teeth)) % 360.0 * 60_000.0).round();
        let phi = phi as i64;
        let _ = writeln!(
            text,
            "g r{k}a +- {phi} 0 dr t{k}a +- {phi} 0 dt t{k}b +- {phi} dt 0 r{k}b +- {phi} dr 0 \
             ra{k} cos rrx r{k}a rb{k} sin rry r{k}a pa{k} +- hc ra{k} 0 qa{k} +- vc rb{k} 0 \
             ta{k} cos wd2 t{k}a tb{k} sin hd2 t{k}a pb{k} +- hc ta{k} 0 qb{k} +- vc tb{k} 0 \
             tc{k} cos wd2 t{k}b td{k} sin hd2 t{k}b pc{k} +- hc tc{k} 0 qc{k} +- vc td{k} 0 \
             re{k} cos rrx r{k}b rf{k} sin rry r{k}b pd{k} +- hc re{k} 0 qd{k} +- vc rf{k} 0 \
             va{k} at2 re{k} rf{k} vb{k} at2 ra{k} rb{k}"
        );
    }
    for k in 0..teeth {
        let next = (k + 1) % teeth;
        let _ = writeln!(
            text,
            "g s{k} +- vb{next} 0 va{k} u{k} +- s{k} 21600000 0 w{k} ?: s{k} s{k} u{k}"
        );
    }
    // Words go between the teeth of the sides, which few teeth leave less
    // room for.
    let (across, down) = if teeth > 6 { (75, 64) } else { (71, 70) };
    let _ = writeln!(
        text,
        "g tx */ rrx {across} 100 ty */ rry {down} 100 il +- hc 0 tx it +- vc 0 ty ir +- hc tx 0 \
         ib +- vc ty 0"
    );
    text.push_str("t il it ir ib\np\nM pa0 qa0");
    for k in 0..teeth {
        let _ = write!(
            text,
            " L pb{k} qb{k} L pc{k} qc{k} L pd{k} qd{k} A rrx rry va{k} w{k}"
        );
    }
    text.push_str(" Z");
    text
}

/// One drawing in an action button: fill shade and commands in fractions
/// of the icon square, which is three quarters of the shorter side.
type Icon = (&'static str, &'static str);

fn icons(name: &str) -> &'static [Icon] {
    match name {
        "Home" => &[
            ("dl", "M 0.69 0.35 L 0.69 0.07 L 0.81 0.07 L 0.81 0.42 Z"),
            ("dl", "M 0.127 0.5 L 0.873 0.5 L 0.873 1 L 0.127 1 Z"),
            ("dk", "M 0.5 0 L 1 0.5 L 0 0.5 Z"),
            ("dk", "M 0.44 0.75 L 0.56 0.75 L 0.56 1 L 0.44 1 Z"),
        ],
        "Help" => &[
            (
                "dk",
                "M 0.22 0.3 C 0.22 0.12 0.35 0 0.5 0 C 0.66 0 0.78 0.12 0.78 0.28 \
                 C 0.78 0.42 0.66 0.46 0.6 0.52 L 0.57 0.55 L 0.57 0.75 L 0.43 0.75 L 0.43 0.5 \
                 C 0.43 0.42 0.56 0.4 0.6 0.3 C 0.61 0.22 0.56 0.15 0.5 0.15 \
                 C 0.43 0.15 0.38 0.22 0.38 0.29 Z",
            ),
            ("dk", "M 0.39 0.89 A 0.11 0.11 cd2 cd2 A 0.11 0.11 0 cd2 Z"),
        ],
        "Information" => &[
            ("dk", "M 0 0.5 A 0.5 0.5 cd2 cd2 A 0.5 0.5 0 cd2 Z"),
            (
                "lt",
                "M 0.405 0.126 A 0.095 0.095 cd2 cd2 A 0.095 0.095 0 cd2 Z",
            ),
            (
                "lt",
                "M 0.31 0.32 L 0.6 0.32 L 0.6 0.8 L 0.69 0.8 L 0.69 0.87 L 0.31 0.87 \
                 L 0.31 0.8 L 0.4 0.8 L 0.4 0.38 L 0.31 0.38 Z",
            ),
        ],
        "BackPrevious" => &[("dk", "M 1 0 L 1 1 L 0 0.5 Z")],
        "ForwardNext" => &[("dk", "M 0 0 L 1 0.5 L 0 1 Z")],
        "Beginning" => &[
            ("dk", "M 0 0 L 0.126 0 L 0.126 1 L 0 1 Z"),
            ("dk", "M 1 0 L 1 1 L 0.24 0.5 Z"),
        ],
        "End" => &[
            ("dk", "M 0.874 0 L 1 0 L 1 1 L 0.874 1 Z"),
            ("dk", "M 0 0 L 0 1 L 0.76 0.5 Z"),
        ],
        "Return" => &[(
            "dk",
            "M 0 0.25 L 0 0.56 A 0.44 0.44 cd2 -10800000 L 0.88 0.25 L 1 0.25 \
             L 0.75 0 L 0.49 0.25 L 0.62 0.25 L 0.62 0.56 A 0.185 0.185 0 cd2 L 0.25 0.25 Z",
        )],
        "Document" => &[
            ("dl", "M 0.12 0 L 0.63 0 L 0.88 0.25 L 0.88 1 L 0.12 1 Z"),
            ("lt", "M 0.63 0 L 0.63 0.25 L 0.88 0.25 Z"),
        ],
        "Sound" => &[
            (
                "dk",
                "M 0 0.31 L 0.31 0.31 L 0.62 0 L 0.62 1 L 0.31 0.69 L 0 0.69 Z",
            ),
            (
                "n",
                "M 0.75 0.32 L 1 0.13 M 0.77 0.5 L 1 0.5 M 0.75 0.68 L 1 0.87",
            ),
        ],
        "Movie" => &[(
            "dk",
            "M 0 0.24 L 0.07 0.24 L 0.09 0.26 L 0.75 0.26 L 0.79 0.31 L 0.79 0.34 L 0.91 0.34 \
             L 0.95 0.3 L 1 0.3 L 1 0.67 L 0.95 0.68 L 0.89 0.62 L 0.79 0.62 L 0.78 0.72 \
             L 0.11 0.72 L 0.1 0.43 L 0.07 0.45 L 0 0.44 Z",
        )],
        _ => &[],
    }
}

/// Guides for the fractions an action button's icon uses.
struct Fractions {
    guides: String,
    seen: Vec<String>,
}

impl Fractions {
    /// The guide holding the position `value` of the icon square along an axis.
    fn position(&mut self, axis: char, value: &str) -> String {
        let key = format!("{axis}{}", value.replace('.', "_"));
        if !self.seen.contains(&key) {
            let origin = if axis == 'x' { "x0" } else { "y0" };
            let _ = write!(
                self.guides,
                " d{key} */ sq {} 1000 {key} +- {origin} d{key} 0",
                thousandths(value)
            );
            self.seen.push(key.clone());
        }
        key
    }

    /// The guide holding a length of the icon square.
    fn length(&mut self, value: &str) -> String {
        let key = format!("r{}", value.replace('.', "_"));
        if !self.seen.contains(&key) {
            let _ = write!(self.guides, " {key} */ sq {} 1000", thousandths(value));
            self.seen.push(key.clone());
        }
        key
    }
}

fn thousandths(value: &str) -> i64 {
    (value.parse::<f64>().unwrap_or(0.0) * 1000.0).round() as i64
}

/// `actionButton*`: a rectangle with a darker icon in the middle.
pub fn action_button(kind: &str) -> String {
    let mut fractions = Fractions {
        guides: String::from("g sq */ ss 3 4 half */ sq 1 2 x0 +- hc 0 half y0 +- vc 0 half"),
        seen: Vec::new(),
    };
    let mut paths = String::from("p\nM l t L r t L r b L l b Z");
    for (shade, commands) in icons(kind) {
        let _ = write!(paths, "\np {shade}\n");
        let words: Vec<&str> = commands.split_whitespace().collect();
        let mut at = 0;
        while at < words.len() {
            let word = words[at];
            let count = match word {
                "M" | "L" => 2,
                "C" => 6,
                "A" => 4,
                _ => 0,
            };
            paths.push_str(word);
            for slot in 0..count {
                let value = words.get(at + 1 + slot).copied().unwrap_or("0");
                let token = match (word, slot) {
                    ("A", 0 | 1) => fractions.length(value),
                    ("A", _) => value.to_string(),
                    (_, slot) => fractions.position(if slot % 2 == 0 { 'x' } else { 'y' }, value),
                };
                paths.push(' ');
                paths.push_str(&token);
            }
            paths.push(' ');
            at += 1 + count;
        }
    }
    format!(
        "actionButton{kind}\n{}\nt l t r b\n{}",
        fractions.guides,
        paths.trim_end()
    )
}

/// A ribbon whose tails and middle follow an ellipse, `flip` for the
/// version that bends the other way. The curves are parabolas written as
/// quadratic curves: the band is `adj1` deep, the middle `adj2` wide and
/// the fold `adj3` high. Drawn from the shape's look, not Office's formulas.
pub fn ellipse_ribbon(name: &str, flip: bool) -> String {
    let y = |value: &str| -> String {
        if flip {
            format!("f_{value}")
        } else {
            value.to_string()
        }
    };
    let mut text = format!("{name}\na adj1 25000\na adj2 50000\na adj3 12500\n");
    text.push_str(
        "g a1 pin 0 adj1 75000 a2 pin 25000 adj2 75000 a3 pin 0 adj3 50000 c */ h a1 200000 \
         dy */ h a3 100000 dx2 */ w a2 200000 x2 +- hc 0 dx2 x9 +- hc dx2 0 x5 +- x2 wd8 0 \
         x6 +- x9 0 wd8 xm1 */ x5 1 2 xm2 +- w 0 xm1 ws */ wd2 wd2 1 xr8 +- r 0 wd8\n",
    );
    text.push_str(
        "g d5 +- x5 0 hc q5 */ d5 d5 ws da +- x2 0 hc qa */ da da ws dm +- xm1 0 hc qm */ dm dm ws \
         d8 +- wd8 0 hc q8 */ d8 d8 ws\n",
    );
    text.push_str(
        "g o5 +- 1 0 q5 om +- 1 0 qm o8 +- 1 0 q8 oa +- 1 0 qa \
         yt5 */ c o5 1 ytm */ c om 1 yt8 */ c o8 1 yta */ c oa 1 \
         cq5 */ c q5 1 cqm */ c qm 1 cq8 */ c q8 1 cqa */ c qa 1\n",
    );
    text.push_str(
        "g yb5 +- b 0 cq5 ybm +- b 0 cqm yb8 +- b 0 cq8 ybl +- b 0 c \
         tb5 +- yb5 0 dy tbm +- ybm 0 dy tb8 +- yb8 0 dy tbl +- ybl 0 dy \
         p5 +- yt5 dy 0 pa +- yta dy 0 pc +- c dy 0 \
         ctt0 */ ytm 2 1 ctt1 */ yt5 1 2 ctt +- ctt0 0 ctt1 \
         ctb0 */ tbm 2 1 ctb1 +- tb5 tbl 0 ctb2 */ ctb1 1 2 ctb +- ctb0 0 ctb2 \
         ctp +- c cqa 0 ctpd +- ctp dy 0 ybc +- b cqa 0 yba +- b 0 cqa \
         yn0 +- yt8 tb8 0 yn */ yn0 1 2\n",
    );
    if flip {
        text.push_str(
            "g f_t +- b 0 t f_yt5 +- b 0 yt5 f_ctt +- b 0 ctt f_tb5 +- b 0 tb5 f_tbl +- b 0 tbl \
             f_ctb +- b 0 ctb f_yn +- b 0 yn f_pa +- b 0 pa f_p5 +- b 0 p5 \
             f_ctpd +- b 0 ctpd f_yba +- b 0 yba f_ybc +- b 0 ybc f_t2 +- b 0 yba f_b2 +- b 0 pc\n",
        );
        text.push_str("t x2 f_t2 x9 f_b2\n");
    } else {
        text.push_str("t x2 pc x9 yba\n");
    }
    let (t, yt5, ctt, tb5, tbl, ctb, yn, pa, p5, ctpd, yba, ybc) = (
        y("t"),
        y("yt5"),
        y("ctt"),
        y("tb5"),
        y("tbl"),
        y("ctb"),
        y("yn"),
        y("pa"),
        y("p5"),
        y("ctpd"),
        y("yba"),
        y("ybc"),
    );
    let t = if flip { "b".to_string() } else { t };
    let _ = write!(
        text,
        "p\nM l {t} Q xm1 {ctt} x5 {yt5} L x5 {tb5} Q xm1 {ctb} l {tbl} L wd8 {yn} Z \
         M r {t} Q xm2 {ctt} x6 {yt5} L x6 {tb5} Q xm2 {ctb} r {tbl} L xr8 {yn} Z\n\
         p dk\nM x2 {pa} L x5 {yt5} L x5 {p5} Z M x9 {pa} L x6 {yt5} L x6 {p5} Z\n\
         p\nM x2 {pa} Q hc {ctpd} x9 {pa} L x9 {yba} Q hc {ybc} x2 {yba} Z"
    );
    text
}

/// How the curved arrow, drawn pointing right with its band round the
/// left, is turned into the other three.
#[derive(Clone, Copy)]
pub struct Turn {
    pub transpose: bool,
    pub flip_x: bool,
    pub flip_y: bool,
}

/// `curvedRightArrow` and its three turns. The band is a vertical strip
/// following half an ellipse, the far half shown darker. Adjustments are
/// the band thickness, the head's half height and its length, as in
/// Office; the outline itself is drawn from the shape's look.
pub fn curved_arrow(name: &str, turn: Turn) -> String {
    let (gw, gh) = if turn.transpose {
        ("h", "w")
    } else {
        ("w", "h")
    };
    let mut text = format!("{name}\na adj1 25000\na adj2 25000\na adj3 25000\n");
    let _ = writeln!(
        text,
        "g mx2 */ 50000 {gh} ss a2 pin 0 adj2 mx2 a1 pin 0 adj1 a2 mx3 */ 50000 {gw} ss \
         a3 pin 0 adj3 mx3 th */ ss a1 100000 aw */ ss a2 100000 ah */ ss a3 100000 \
         th2 */ th 1 2 gx +- {gw} 0 ah yc +- {gh} 0 aw cy0 +- th2 yc 0 cy */ cy0 1 2 \
         ry +- cy 0 th2 la +- cy 0 th2 lb +- cy th2 0 ya +- yc 0 aw yb +- yc aw 0 \
         yd +- yc th2 0 ye +- yc 0 th2 gw4 */ {gw} 1 4"
    );
    let mut points = 0;
    let mut place = |x: &str, y: &str, word: &str, text: &mut String, out: &mut String| {
        let (px, py) = if turn.transpose { (y, x) } else { (x, y) };
        let flip = |value: &str, flipped: bool, size: &str| {
            if flipped {
                format!("+- {size} 0 {value}")
            } else {
                format!("+- {value} 0 0")
            }
        };
        let _ = writeln!(
            text,
            "g ux{points} {} uy{points} {}",
            flip(px, turn.flip_x, "w"),
            flip(py, turn.flip_y, "h")
        );
        let _ = write!(out, " {word} ux{points} uy{points}");
        points += 1;
    };
    let mut dark = String::new();
    let mut light = String::new();
    place("0", "la", "M", &mut text, &mut dark);
    arc(&mut dark, turn, 180.0, 90.0);
    place(gw, "0", "L", &mut text, &mut dark);
    place(gw, "th", "L", &mut text, &mut dark);
    place("gx", "th", "L", &mut text, &mut dark);
    arc(&mut dark, turn, 270.0, -90.0);
    dark.push_str(" Z");
    place("0", "la", "M", &mut text, &mut light);
    arc(&mut light, turn, 180.0, -90.0);
    place("gx", "ya", "L", &mut text, &mut light);
    place(gw, "yc", "L", &mut text, &mut light);
    place("gx", "yb", "L", &mut text, &mut light);
    place("gx", "yd", "L", &mut text, &mut light);
    arc(&mut light, turn, 90.0, 90.0);
    light.push_str(" Z");
    let mut corners = String::new();
    place("gw4", "th", "M", &mut text, &mut corners);
    place("gx", "ye", "M", &mut text, &mut corners);
    let (first, second) = (points - 2, points - 1);
    let _ = writeln!(
        text,
        "g il min ux{first} ux{second} ir max ux{first} ux{second} \
         it min uy{first} uy{second} ib max uy{first} uy{second}\nt il it ir ib"
    );
    // The turned radii: across the frame and along it.
    let _ = write!(text, "p dl\n{}\np\n{}", dark.trim(), light.trim());
    text
}

/// An arc of the base drawing, turned; angles in degrees clockwise.
fn arc(out: &mut String, turn: Turn, start: f64, sweep: f64) {
    let (mut start, mut sweep) = (start, sweep);
    if turn.transpose {
        start = 90.0 - start;
        sweep = -sweep;
    }
    if turn.flip_x {
        start = 180.0 - start;
        sweep = -sweep;
    }
    if turn.flip_y {
        start = -start;
        sweep = -sweep;
    }
    let start = (start.rem_euclid(360.0) * 60_000.0).round() as i64;
    let sweep = (sweep * 60_000.0).round() as i64;
    let (across, along) = if turn.transpose {
        ("ry", "gx")
    } else {
        ("gx", "ry")
    };
    let _ = write!(out, " A {across} {along} {start} {sweep}");
}
