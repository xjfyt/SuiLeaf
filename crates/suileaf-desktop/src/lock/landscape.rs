//! 岁笺锁屏的江渡图。山岸按 1000 × 800 的画幅展开，小景保持各自比例。
//! 左上天空和左下近岸留给品牌与日期，右侧为表单保留低对比度的远景。

use plinth_render::{Color, ColorStop, FillRule, Frame, GradientShape, Path, Rect};

// 主题只切换色板。前景承托日期，夜间的月光与水面高光单独提亮。
struct Palette {
    sky: [u32; 3],
    halo: [u32; 2],
    disc: [u32; 2],
    cloud: u32,
    birds: u32,
    far_peaks: [u32; 2],
    mist: u32,
    east_ridge: [u32; 2],
    west_ridge: [u32; 2],
    foothills: [u32; 2],
    lake: [u32; 3],
    reflection: u32,
    shadows: u32,
    glints: u32,
    pagoda: u32,
    island: [u32; 2],
    wake: u32,
    canopy: u32,
    hull: u32,
    hat: u32,
    bank: [u32; 2],
    reeds: u32,
    foreground: [u32; 2],
}

const DAY: Palette = Palette {
    sky: [0xcce6ff, 0xb7d9fb, 0xf7fbff],
    halo: [0xfffcf0, 0xfff9e7],
    disc: [0xfffffb, 0xfff9e9],
    cloud: 0xf0f7ff,
    birds: 0x3769a5,
    far_peaks: [0x94bff0, 0xf3f9ff],
    mist: 0xf8fcff,
    east_ridge: [0x72aaf0, 0xe4f2ff],
    west_ridge: [0x558ee0, 0xc9e5ff],
    foothills: [0x3776c4, 0x97c7f8],
    lake: [0xf3faff, 0xa6d3ff, 0x559be6],
    reflection: 0xfff7db,
    shadows: 0xc6e3ff,
    glints: 0xfffffa,
    pagoda: 0x3d71ab,
    island: [0x2f64aa, 0x68a4e1],
    wake: 0x74afea,
    canopy: 0x5587bd,
    hull: 0x153e79,
    hat: 0xf8fbff,
    bank: [0x69aaee, 0x4785cd],
    reeds: 0x316ebc,
    foreground: [0x245ea5, 0x183d76],
};

const NIGHT: Palette = Palette {
    sky: [0x081a3d, 0x224a7b, 0x799dc1],
    halo: [0xdceffe, 0x8ebeed],
    disc: [0xffffff, 0xe1f1ff],
    cloud: 0x799aba,
    birds: 0xa7c8e8,
    far_peaks: [0x365d8e, 0x789dc3],
    mist: 0x92b0cf,
    east_ridge: [0x1e4371, 0x6286ab],
    west_ridge: [0x173963, 0x436c99],
    foothills: [0x10294f, 0x2a527d],
    lake: [0x709ac5, 0x2e598c, 0x193b68],
    reflection: 0xd7efff,
    shadows: 0x386396,
    glints: 0xc6e7ff,
    pagoda: 0x182f53,
    island: [0x0e2346, 0x27456c],
    wake: 0x214777,
    canopy: 0x5b85ae,
    hull: 0x081934,
    hat: 0xb9d8f6,
    bank: [0x204470, 0x152f55],
    reeds: 0x10284c,
    foreground: [0x0a1f40, 0x050f24],
};

pub(super) fn draw(f: &mut Frame<'_>, area: Rect, dark: bool) {
    if area.w <= 0.0 || area.h <= 0.0 {
        return;
    }
    f.within_damage(area, |f| {
        let palette = if dark { &NIGHT } else { &DAY };
        let mut p = Path::new();
        let scale = (area.w / 1050.).min(area.h / 720.);
        let light_x = area.x + area.w * 0.32;
        sky(f, area, &mut p, light_x, scale, palette);
        hills(f, area, &mut p, palette);
        water(f, area, &mut p, light_x, scale, palette);
        island(f, area, &mut p, scale, palette);
        boat(f, area, &mut p, scale, palette);
        shore(f, area, &mut p, palette);
    });
}

fn ink(f: &mut Frame<'_>, area: Rect, p: &mut Path, color: u32) {
    f.fill_path(p, FillRule::NonZero, Color::hex(color), area);
    p.clear();
}

// 山顶到山脚的颜色独立于路径边界，近岸可直接延伸至窗口底部。
fn wash(f: &mut Frame<'_>, a: Rect, p: &mut Path, range: [f32; 2], colors: [u32; 2]) {
    let [top, bottom] = range;
    f.fill_path_gradient(
        p,
        FillRule::NonZero,
        GradientShape::Linear(180.),
        &[
            ColorStop::new(Color::hex(colors[0]), 0.),
            ColorStop::new(Color::hex(colors[1]), 1.),
        ],
        Rect::new(
            a.x,
            a.y + a.h * top / 800.,
            a.w,
            a.h * (bottom - top) / 800.,
        ),
        a,
    );
    p.clear();
}

fn sky(f: &mut Frame<'_>, a: Rect, p: &mut Path, light_x: f32, s: f32, colors: &Palette) {
    let cy = a.y + a.h * 0.34;
    let r = 50. * s;
    f.fill_gradient(
        Rect::new(a.x, a.y, a.w, a.h * 0.57),
        0.,
        GradientShape::Linear(180.),
        &[
            ColorStop::new(Color::hex(colors.sky[0]), 0.),
            ColorStop::new(Color::hex(colors.sky[1]), 0.55),
            ColorStop::new(Color::hex(colors.sky[2]), 0.96),
        ],
        a,
    );
    f.fill_gradient(
        Rect::new(light_x - 5. * r, cy - 4. * r, 10. * r, 8. * r),
        0.,
        GradientShape::Radial,
        &[
            ColorStop::new(Color::hex(colors.halo[0]), 0.),
            ColorStop::new(Color::hex(colors.halo[1]).alpha(0.46), 0.17),
            ColorStop::new(Color::hex(colors.halo[1]).alpha(0.), 0.68),
        ],
        a,
    );
    f.fill_gradient(
        Rect::new(light_x - r, cy - r, r * 2., r * 2.),
        r,
        GradientShape::Linear(180.),
        &[
            ColorStop::new(Color::hex(colors.disc[0]), 0.),
            ColorStop::new(Color::hex(colors.disc[1]), 1.),
        ],
        a,
    );
    let x = |v: f32| light_x + v * s;
    let y = |v: f32| cy + v * s;
    p.move_to(x(-155.), y(10.))
        .quad_to(x(-95.), y(9.), x(-85.), y(6.))
        .quad_to(x(-69.), y(-4.), x(-53.), y(6.))
        .quad_to(x(-34.), y(4.), x(-25.), y(8.))
        .line_to(x(8.), y(10.))
        .close()
        .move_to(x(11.), y(25.))
        .quad_to(x(53.), y(22.), x(64.), y(20.))
        .quad_to(x(78.), y(19.), x(84.), y(23.))
        .line_to(x(134.), y(25.))
        .close();
    ink(f, a, p, colors.cloud);
    for (offset, rise, size) in [
        (0.107, 0.313, 0.82),
        (0.145, 0.278, 1.),
        (0.177, 0.322, 0.65),
    ] {
        let x = |v: f32| a.x + a.w * offset + v * s * size;
        let y = |v: f32| a.y + a.h * rise + v * s * size;
        p.move_to(x(-11.), y(-3.))
            .quad_to(x(-4.), y(-4.), x(0.), y(0.))
            .quad_to(x(3.), y(-6.), x(11.), y(-7.))
            .quad_to(x(3.), y(-4.), x(0.), y(3.))
            .quad_to(x(-4.), y(-2.), x(-11.), y(-3.))
            .close();
    }
    ink(f, a, p, colors.birds);
}

fn hills(f: &mut Frame<'_>, a: Rect, p: &mut Path, colors: &Palette) {
    let x = |v: f32| a.x + a.w * v / 1000.;
    let y = |v: f32| a.y + a.h * v / 800.;
    let base = y(448.) + 1.;
    p.move_to(x(0.), y(308.))
        .quad_to(x(60.), y(349.), x(98.), y(334.))
        .cubic_to(x(153.), y(316.), x(177.), y(254.), x(225.), y(307.))
        .quad_to(x(240.), y(313.), x(250.), y(325.))
        .quad_to(x(266.), y(331.), x(278.), y(344.))
        .quad_to(x(323.), y(368.), x(375.), y(336.))
        .quad_to(x(387.), y(333.), x(403.), y(319.))
        .cubic_to(x(471.), y(268.), x(479.), y(266.), x(526.), y(255.))
        .cubic_to(x(590.), y(207.), x(626.), y(328.), x(688.), y(314.))
        .quad_to(x(721.), y(300.), x(769.), y(323.))
        .cubic_to(x(877.), y(352.), x(897.), y(253.), x(1000.), y(229.))
        .line_to(x(1000.), base)
        .line_to(x(0.), base)
        .close();
    wash(f, a, p, [246., 404.], colors.far_peaks);

    // 两层山脊之间留一缕薄雾。
    p.move_to(x(127.), y(376.))
        .quad_to(x(300.), y(342.), x(434.), y(358.))
        .quad_to(x(336.), y(355.), x(292.), y(372.))
        .quad_to(x(241.), y(386.), x(217.), y(408.))
        .close();
    ink(f, a, p, colors.mist);
    p.move_to(x(96.), base)
        .quad_to(x(148.), y(430.), x(213.), y(418.))
        .cubic_to(x(256.), y(407.), x(289.), y(370.), x(341.), y(374.))
        .quad_to(x(369.), y(378.), x(395.), y(356.))
        .quad_to(x(413.), y(342.), x(422.), y(343.))
        .quad_to(x(436.), y(337.), x(445.), y(325.))
        .cubic_to(x(531.), y(273.), x(587.), y(383.), x(683.), y(360.))
        .quad_to(x(730.), y(352.), x(757.), y(370.))
        .quad_to(x(880.), y(411.), x(1000.), y(295.))
        .line_to(x(1000.), base)
        .close();
    wash(f, a, p, [300., 449.], colors.east_ridge);
    p.move_to(x(0.), y(290.))
        .quad_to(x(41.), y(294.), x(79.), y(332.))
        .quad_to(x(118.), y(369.), x(141.), y(363.))
        .cubic_to(x(189.), y(358.), x(212.), y(421.), x(284.), y(431.))
        .quad_to(x(335.), y(442.), x(380.), base)
        .line_to(x(0.), base)
        .close();
    wash(f, a, p, [291., 448.], colors.west_ridge);
    p.move_to(x(0.), y(352.))
        .quad_to(x(84.), y(379.), x(97.), y(399.))
        .quad_to(x(121.), y(428.), x(201.), y(434.))
        .line_to(x(273.), base)
        .line_to(x(0.), base)
        .close()
        .move_to(x(475.), base)
        .cubic_to(x(531.), y(440.), x(557.), y(386.), x(641.), y(395.))
        .quad_to(x(703.), y(398.), x(738.), y(412.))
        .cubic_to(x(852.), y(452.), x(902.), y(351.), x(1000.), y(342.))
        .line_to(x(1000.), base)
        .close();
    wash(f, a, p, [347., 451.], colors.foothills);
}

fn water(f: &mut Frame<'_>, a: Rect, p: &mut Path, light_x: f32, s: f32, colors: &Palette) {
    let x = |v: f32| a.x + a.w * v / 1000.;
    let y = |v: f32| a.y + a.h * v / 800.;
    let lake = Rect::new(a.x, y(448.), a.w, a.h * 0.27);
    f.fill_gradient(
        lake,
        0.,
        GradientShape::Linear(180.),
        &[
            ColorStop::new(Color::hex(colors.lake[0]), 0.),
            ColorStop::new(Color::hex(colors.lake[1]), 0.52),
            ColorStop::new(Color::hex(colors.lake[2]), 1.),
        ],
        a,
    );
    f.fill_gradient(
        Rect::new(light_x - 140. * s, y(277.), 280. * s, a.h * 0.47),
        0.,
        GradientShape::Radial,
        &[
            ColorStop::new(Color::hex(colors.reflection).alpha(0.52), 0.),
            ColorStop::new(Color::hex(colors.reflection).alpha(0.), 0.68),
        ],
        lake,
    );
    p.move_to(x(0.), y(448.))
        .line_to(x(202.), y(448.))
        .quad_to(x(123.), y(451.), x(76.), y(466.))
        .line_to(x(123.), y(467.))
        .line_to(x(0.), y(483.))
        .close()
        .move_to(x(1000.), y(448.))
        .line_to(x(753.), y(448.))
        .quad_to(x(964.), y(471.), x(1000.), y(498.))
        .close();
    ink(f, a, p, colors.shadows);
    for (v, dx, width, height) in [
        (450., 0., 65., 2.),
        (454., -4., 47., 1.4),
        (459., 4., 36., 1.5),
        (464., -8., 50., 2.2),
        (470., 9., 39., 1.4),
        (476., -3., 30., 2.3),
        (485., -15., 32., 1.5),
        (489., 14., 34., 2.4),
        (499., -8., 60., 2.),
        (512., 5., 30., 2.),
        (522., -19., 26., 1.5),
        (541., 3., 65., 2.3),
        (560., -8., 26., 1.5),
        (579., 14., 37., 1.6),
    ] {
        let center = light_x + dx * s;
        p.move_to(center - width * s * 0.5, y(v))
            .quad_to(center, y(v - height), center + width * s * 0.5, y(v))
            .quad_to(center, y(v + height), center - width * s * 0.5, y(v))
            .close();
    }
    ink(f, a, p, colors.glints);
}

fn island(f: &mut Frame<'_>, a: Rect, p: &mut Path, s: f32, colors: &Palette) {
    let x = |v: f32| a.x + a.w * v / 1000.;
    let y = |v: f32| a.y + a.h * v / 800.;
    // 远岸塔影、淡色的三重飞檐。
    let tx = |v: f32| x(431.) + v * s;
    let ty = |v: f32| y(449.) + v * s;
    p.move_to(tx(-6.), ty(0.))
        .line_to(tx(-4.), ty(-39.))
        .line_to(tx(0.), ty(-56.))
        .line_to(tx(4.), ty(-39.))
        .line_to(tx(6.), ty(0.))
        .close();
    for (v, w) in [(-14., 15.), (-26., 12.), (-38., 10.)] {
        p.move_to(tx(-w), ty(v - 2.))
            .quad_to(tx(-w / 2.), ty(v - 2.), tx(0.), ty(v - 10.))
            .quad_to(tx(w / 2.), ty(v - 2.), tx(w), ty(v - 2.))
            .quad_to(tx(0.), ty(v + 4.), tx(-w), ty(v - 2.))
            .close();
    }
    ink(f, a, p, colors.pagoda);

    p.move_to(x(360.), y(475.))
        .quad_to(x(401.), y(469.), x(419.), y(447.))
        .quad_to(x(437.), y(440.), x(461.), y(445.))
        .quad_to(x(505.), y(432.), x(558.), y(400.))
        .cubic_to(x(607.), y(370.), x(634.), y(462.), x(746.), y(472.))
        .line_to(x(553.), y(474.))
        .line_to(x(623.), y(479.))
        .close();
    for (pos, base, h) in [
        (401., 466., 24.),
        (413., 462., 34.),
        (421., 451., 20.),
        (446., 451., 32.),
        (461., 451., 46.),
        (477., 448., 37.),
        (488., 444., 51.),
        (503., 436., 35.),
        (515., 431., 54.),
    ] {
        let tx = |k: f32| x(pos) + k * h * s;
        let ty = |k: f32| y(base) - k * h * s;
        p.move_to(tx(-0.04), ty(0.))
            .line_to(tx(-0.04), ty(0.15))
            .line_to(tx(-0.24), ty(0.1))
            .line_to(tx(-0.09), ty(0.42))
            .line_to(tx(-0.17), ty(0.36))
            .line_to(tx(0.), ty(1.))
            .line_to(tx(0.18), ty(0.38))
            .line_to(tx(0.09), ty(0.42))
            .line_to(tx(0.26), ty(0.14))
            .line_to(tx(0.04), ty(0.17))
            .line_to(tx(0.04), ty(0.))
            .close();
    }
    wash(f, a, p, [376., 476.], colors.island);
}

fn boat(f: &mut Frame<'_>, a: Rect, p: &mut Path, s: f32, colors: &Palette) {
    let x = |v: f32| a.x + a.w * 0.22 + v * s;
    let y = |v: f32| a.y + a.h * 0.66 + v * s;
    p.move_to(x(-86.), y(10.))
        .quad_to(x(-25.), y(6.), x(53.), y(10.))
        .line_to(x(2.), y(11.))
        .line_to(x(18.), y(14.))
        .line_to(x(-34.), y(12.))
        .close();
    ink(f, a, p, colors.wake);
    p.move_to(x(-20.), y(0.))
        .quad_to(x(-21.), y(-16.), x(-12.), y(-16.))
        .line_to(x(7.), y(-16.))
        .quad_to(x(15.), y(-16.), x(16.), y(0.))
        .close();
    ink(f, a, p, colors.canopy);
    p.move_to(x(3.), y(0.))
        .cubic_to(x(2.), y(-18.), x(14.), y(-20.), x(14.), y(0.))
        .close()
        .move_to(x(19.), y(-1.))
        .quad_to(x(21.), y(-15.), x(25.), y(-14.))
        .line_to(x(30.), y(-1.))
        .close()
        .move_to(x(24.), y(-16.))
        .line_to(x(25.), y(-17.))
        .line_to(x(46.), y(8.))
        .line_to(x(43.), y(8.))
        .close()
        .move_to(x(-46.), y(-4.))
        .quad_to(x(-9.), y(3.), x(38.), y(-3.))
        .line_to(x(30.), y(5.))
        .line_to(x(-27.), y(5.))
        .quad_to(x(-42.), y(4.), x(-46.), y(-4.))
        .close();
    ink(f, a, p, colors.hull);
    p.move_to(x(18.), y(-14.))
        .line_to(x(23.), y(-19.))
        .line_to(x(30.), y(-14.))
        .close();
    ink(f, a, p, colors.hat);
}

fn shore(f: &mut Frame<'_>, a: Rect, p: &mut Path, colors: &Palette) {
    let x = |v: f32| a.x + a.w * v / 1000.;
    let y = |v: f32| a.y + a.h * v / 800.;
    p.move_to(x(0.), y(484.))
        .cubic_to(x(84.), y(509.), x(101.), y(591.), x(282.), y(605.))
        .quad_to(x(461.), y(605.), x(571.), y(533.))
        .cubic_to(x(731.), y(433.), x(822.), y(652.), x(1000.), y(502.))
        .line_to(x(1000.), y(662.))
        .line_to(x(0.), y(662.))
        .close();
    wash(f, a, p, [510., 655.], colors.bank);

    // 芦叶随风偏向湖心，避开小舟和倒影。
    for (base, foot, reach, height) in [
        (23., 600., -35., 164.),
        (26., 603., 6., 147.),
        (25., 606., 59., 185.),
        (39., 604., 84., 108.),
        (84., 622., -3., 119.),
        (80., 617., 57., 106.),
        (94., 618., 79., 65.),
        (446., 638., -72., 93.),
        (452., 627., -31., 126.),
        (461., 623., 39., 102.),
        (478., 601., -39., 91.),
        (495., 596., 40., 121.),
    ] {
        let sign = if reach < 0. { -1. } else { 1. };
        p.move_to(x(base), y(foot))
            .quad_to(
                x(base - 12. * sign),
                y(foot - height * 0.7),
                x(base + reach),
                y(foot - height),
            )
            .quad_to(
                x(base),
                y(foot - height * 0.6),
                x(base + 9. * sign),
                y(foot),
            )
            .close();
    }
    ink(f, a, p, colors.reeds);
    p.move_to(x(0.), y(514.))
        .cubic_to(x(92.), y(534.), x(175.), y(677.), x(324.), y(637.))
        .quad_to(x(399.), y(617.), x(500.), y(575.))
        .cubic_to(x(710.), y(473.), x(808.), y(670.), x(1000.), y(529.))
        .line_to(x(1000.), y(662.))
        .line_to(x(0.), y(662.))
        .close();
    ink(f, a, p, colors.reeds);
    p.move_to(x(0.), y(571.))
        .quad_to(x(66.), y(574.), x(148.), y(610.))
        .cubic_to(x(266.), y(667.), x(361.), y(657.), x(500.), y(603.))
        .cubic_to(x(672.), y(527.), x(844.), y(691.), x(1000.), y(552.))
        .line_to(x(1000.), a.bottom() + 1.)
        .line_to(x(0.), a.bottom() + 1.)
        .close();
    wash(f, a, p, [565., 800.], colors.foreground);
}
