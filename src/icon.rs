//! Icono de winlite dibujado por codigo (lo usan la ventana y `build.rs`).

/// RGBA de `n`x`n`: cuadrado azul redondeado con una marca de verificacion.
pub fn rgba(n: usize) -> Vec<u8> {
    let scale = 64.0 / n as f32;
    let inside = |x: f32, y: f32| {
        let (cx, cy) = ((x - 31.5).abs() - 23.0, (y - 31.5).abs() - 23.0);
        let (qx, qy) = (cx.max(0.0), cy.max(0.0));
        (qx * qx + qy * qy).sqrt() - 8.0 <= 0.0 && cx.max(cy) <= 8.0
    };
    let seg = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        ((px - a.0 - t * dx).powi(2) + (py - a.1 - t * dy).powi(2)).sqrt()
    };
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 * scale, y as f32 * scale);
            if !inside(fx, fy) {
                continue;
            }
            let shade = 1.0 - fy / 160.0;
            let mut c = [
                (47.0 * shade) as u8,
                (129.0 * shade) as u8,
                (247.0 * shade) as u8,
            ];
            let d = seg(fx, fy, (17.0, 33.0), (28.0, 44.0)).min(seg(
                fx,
                fy,
                (28.0, 44.0),
                (47.0, 20.0),
            ));
            if d < 4.2 {
                c = [255, 255, 255];
            }
            let i = (y * n + x) * 4;
            out[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    out
}
