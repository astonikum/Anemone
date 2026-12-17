use slint::{Rgb8Pixel as Rgb8, SharedPixelBuffer};
pub type Point = (f32, f32);
const LAND: &[u8] = include_bytes!("../ui/land.bin");
const N: i32 = 1200;
const R: f32 = 485.;
fn center(a: Point, b: Point) -> Point {
    let (sa, ca) = a.0.to_radians().sin_cos();
    let (sb, cb) = b.0.to_radians().sin_cos();
    let (sd, cd) = (b.1 - a.1).to_radians().sin_cos();
    let (x, y) = (ca + cb * cd, cb * sd);
    if x.hypot(y) < 1e-5 && (sa + sb).abs() < 1e-5 {
        return (0., a.1 + 90.);
    }
    (
        (sa + sb).atan2(x.hypot(y)).to_degrees(),
        a.1 + y.atan2(x).to_degrees(),
    )
}
fn project((lat, lon): Point, (lat0, lon0): Point) -> (f32, f32, f32) {
    let (s, c) = lat.to_radians().sin_cos();
    let (u, v) = lat0.to_radians().sin_cos();
    let (x, z) = (lon - lon0).to_radians().sin_cos();
    (
        600. + R * c * x,
        600. - R * (s * v - c * z * u),
        s * u + c * z * v,
    )
}
#[inline]
fn light(buf: &mut [Rgb8], x: i32, y: i32, l: f32) {
    if x < 0 || y < 0 || x >= N || y >= N {
        return;
    }
    let p = &mut buf[(y * N + x) as usize];
    p.r = p.r.saturating_add(l as u8);
    p.g = p.g.saturating_add(l as u8);
    p.b = p.b.saturating_add(l as u8);
}
fn dot(buf: &mut [Rgb8], x: f32, y: f32, r: f32, l: f32) {
    let n = r.ceil() as i32;
    for j in -n..=n {
        for i in -n..=n {
            let a = x as i32 + i;
            let b = y as i32 + j;
            let d = ((a as f32 - x).powi(2) + (b as f32 - y).powi(2)).sqrt();
            if d < r {
                light(buf, a, b, l * (r - d).min(1.))
            }
        }
    }
}
const USER: [f32; 3] = [55., 182., 255.];
const SERVER: [f32; 3] = [255., 130., 220.];

fn paint(buf: &mut [Rgb8], (x, y): Point, r: f32, color: [f32; 3], alpha: f32) {
    let size = (buf.len() as f32).sqrt() as i32;
    let n = r.ceil() as i32;
    for j in (y as i32 - n).max(0)..=(y as i32 + n).min(size - 1) {
        for i in (x as i32 - n).max(0)..=(x as i32 + n).min(size - 1) {
            let d = (i as f32 - x).hypot(j as f32 - y);
            if d >= r {
                continue;
            }
            let p = &mut buf[(j * size + i) as usize];
            let mix = |old: u8, new: f32| {
                (old as f32 + (new - old as f32) * alpha * (r - d).min(1.)) as u8
            };
            *p = Rgb8::new(mix(p.r, color[0]), mix(p.g, color[1]), mix(p.b, color[2]));
        }
    }
}

fn marker(buf: &mut [Rgb8], p: Point, color: [f32; 3]) {
    for r in [48., 39., 31.] {
        paint(buf, p, r, color, 0.12);
    }
    paint(buf, p, 23., [15., 16., 24.], 1.);
    paint(buf, p, 20., color, 1.);
    paint(buf, p, 14., [18., 17., 26.], 1.);
    paint(buf, p, 10., color, 1.);
}

// The angular midpoint and tangent span the great circle, including antipodes.
fn route(buf: &mut [Rgb8], a: Point, b: Point, view: Point) {
    let vector = |pt| {
        let (x, y, z) = project(pt, view);
        [(x - 600.) / R, (y - 600.) / R, z]
    };
    let (u, v, m) = (vector(a), vector(b), vector(center(a, b)));
    let delta = [v[0] - u[0], v[1] - u[1], v[2] - u[2]];
    let len = delta[0].hypot(delta[1]).hypot(delta[2]);
    let angle = (len * 0.5).min(1.).asin();
    let steps = ((angle * 2. * R).ceil() as usize).max(1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let (sin, cos) = ((2. * t - 1.) * angle).sin_cos();
        let at = |k: usize| m[k] * cos + delta[k] * sin / len.max(1e-6);
        if at(2) < 0. {
            continue;
        }
        let p = (600. + R * at(0), 600. + R * at(1));
        let color = std::array::from_fn(|k| USER[k] * (1. - t) + SERVER[k] * t);
        paint(buf, p, 11., color, 0.026);
        paint(buf, p, 4., color, 1.);
    }
}
pub type View = (Option<Point>, Option<Point>, bool, Point);
pub type Frame = (SharedPixelBuffer<Rgb8>, SharedPixelBuffer<Rgb8>);
fn background() -> &'static [Rgb8] {
    static SKY: std::sync::OnceLock<Vec<Rgb8>> = std::sync::OnceLock::new();
    SKY.get_or_init(|| {
        let mut buf = vec![Rgb8::new(0, 0, 0); (N * N) as usize];
        let mut seed = 74u32;
        for (i, p) in buf.iter_mut().enumerate() {
            let x = (i as i32 % N - 600) as f32 / R;
            let y = (i as i32 / N - 600) as f32 / R;
            let d = (x * x + y * y).sqrt();
            let h = (1. - y) * 0.5;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let glow = if d > 1. {
                (1. - (d - 1.) * 4.25).max(0.).powi(5) * h
            } else {
                d.powi(12) * h
            };
            let v = if d > 1. {
                14. + if seed % 1200 == 0 {
                    (seed >> 26) as f32
                } else {
                    0.
                }
            } else {
                15. + h * 19. + (seed % 4) as f32
            };
            let edge = (1. - (d - 1.).abs() * 300.).max(0.) * 90. * h;
            *p = Rgb8::new(
                (v + glow * (86. + 38. * x) + edge) as _,
                (v + glow * 26. + edge) as _,
                (v + glow * (93. - 19. * x) + edge) as _,
            );
        }
        buf
    })
}
pub fn render(home: Option<Point>, dest: Option<Point>, live: bool, rotation: Point) -> Frame {
    let a = home.or(dest).unwrap_or((44., 18.));
    let b = dest.unwrap_or(a);
    let mid = center(a, b);
    let tilt = if home.is_some() && dest.is_some() && project(a, mid).2 > 0.4 {
        12.
    } else {
        0.
    };
    let view = (
        (mid.0 - tilt + rotation.0).clamp(-90., 90.),
        mid.1 + rotation.1,
    );
    let mut img = SharedPixelBuffer::<Rgb8>::new(N as _, N as _);
    img.make_mut_slice().copy_from_slice(background());
    let buf = img.make_mut_slice();
    for k in 0..36 {
        for i in -900..=900 {
            let (x, y, z) = project((i as f32 / 10., k as f32 * 10.), view);
            if z > 0. {
                light(buf, x as _, y as _, 10. * z)
            }
        }
    }
    for k in -8..=8 {
        for i in -1800..1800 {
            let (x, y, z) = project((k as f32 * 10., i as f32 / 10.), view);
            if z > 0. {
                light(buf, x as _, y as _, 8. * z)
            }
        }
    }
    for j in -100..100 {
        let lat = j as f32 * 0.89;
        let n = (406. * lat.to_radians().cos()) as i32;
        for i in 0..n {
            let lon = i as f32 * 360. / n as f32 - 180.;
            let idx = ((90. - lat) * 10.) as usize * 3600 + ((lon + 180.) * 10.) as usize;
            if LAND[idx / 8] & (128 >> (idx % 8)) == 0 {
                continue;
            }
            let (x, y, z) = project((lat, lon), view);
            if z > 0. {
                dot(
                    buf,
                    x,
                    y,
                    1.3 + 1.6 * z,
                    (0.25 + z * 0.75) * (147. - y * 0.10),
                )
            }
        }
    }
    let screen = |pt| {
        let (x, y, z) = project(pt, view);
        (z >= -0.00001).then_some((x, y))
    };
    if live && home.is_some() && dest.is_some() {
        route(buf, a, b, view);
    }
    let mut origin = home.and_then(screen);
    let mut server = dest.and_then(screen);
    if let (Some(a), Some(b)) = (&mut origin, &mut server) {
        // Keep nearby endpoints legible on the small globe.
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 72. {
            let (ux, uy) = if len < 1. {
                (1., 0.)
            } else {
                (dx / len, dy / len)
            };
            let offset = (72. - len) / 2.;
            a.0 -= ux * offset;
            a.1 -= uy * offset;
            b.0 += ux * offset;
            b.1 += uy * offset;
        }
        if live && len < 72. {
            for i in 0..=72 {
                let t = i as f32 / 72.;
                paint(
                    buf,
                    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
                    4.,
                    std::array::from_fn(|k| USER[k] * (1. - t) + SERVER[k] * t),
                    1.,
                );
            }
        }
    }
    if let Some(p) = origin {
        marker(buf, p, USER);
    }
    if let Some(p) = server {
        marker(buf, p, SERVER);
    }

    // Area filtering prevents the globe's dot grid aliasing at phone sizes.
    let mut mini = SharedPixelBuffer::<Rgb8>::new(300, 300);
    for (i, p) in mini.make_mut_slice().iter_mut().enumerate() {
        let start = (i / 300) * 4 * N as usize + (i % 300) * 4;
        let mut sum = [0u16; 3];
        for y in 0..4 {
            for x in 0..4 {
                let c = buf[start + y * N as usize + x];
                sum[0] += c.r as u16;
                sum[1] += c.g as u16;
                sum[2] += c.b as u16;
            }
        }
        *p = Rgb8::new((sum[0] / 16) as _, (sum[1] / 16) as _, (sum[2] / 16) as _);
    }
    // Thin rings are hard to distinguish at phone sizes.
    for (point, color) in [(origin, USER), (server, SERVER)] {
        if let Some((x, y)) = point {
            let p = (x / 4., y / 4.);
            paint(mini.make_mut_slice(), p, 7., [15., 16., 24.], 1.);
            paint(mini.make_mut_slice(), p, 5.5, color, 1.);
        }
    }
    (img, mini)
}

#[test]
fn route_only_while_connected() {
    let a = Some((0., 175.));
    let b = Some((0., -175.));
    let (_, off) = render(a, b, false, (0., 0.));
    let (_, on) = render(a, b, true, (0., 0.));
    let pixels = on.as_slice();
    assert!(pixels.iter().any(|c| c.b > 240 && c.r < 100));
    assert!(pixels.iter().any(|c| c.r > 240 && c.g < 150));
    assert!(
        pixels
            .iter()
            .zip(off.as_slice())
            .filter(|(a, b)| a != b)
            .count()
            > 15
    );
}
