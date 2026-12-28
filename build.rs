//! Incrusta icono e informacion de version en los .exe de Windows.
#[cfg(windows)]
#[path = "src/icon.rs"]
mod icon;

/// Archivo .ico con imagenes de 32 bits en varios tamaños.
#[cfg(windows)]
fn ico(sizes: &[usize]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let rgba = icon::rgba(n);
            let mut bmp = vec![];
            // BITMAPINFOHEADER: el alto va duplicado (imagen + mascara).
            for v in [40u32, n as u32, n as u32 * 2] {
                bmp.extend(v.to_le_bytes());
            }
            bmp.extend(1u16.to_le_bytes());
            bmp.extend(32u16.to_le_bytes());
            bmp.extend([0u8; 24]);
            for row in rgba.chunks(n * 4).rev() {
                for p in row.chunks(4) {
                    bmp.extend([p[2], p[1], p[0], p[3]]);
                }
            }
            bmp.extend(vec![0u8; n.div_ceil(32) * 4 * n]);
            bmp
        })
        .collect();
    let mut out = vec![0, 0, 1, 0];
    out.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (&n, img) in sizes.iter().zip(&images) {
        out.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((img.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += img.len();
    }
    images.iter().for_each(|i| out.extend(i));
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    #[cfg(windows)]
    {
        let dir = std::env::var("OUT_DIR").expect("OUT_DIR");
        let path = format!("{dir}/winlite.ico");
        std::fs::write(&path, ico(&[16, 32, 48, 64])).expect("escribir icono");
        let mut res = winresource::WindowsResource::new();
        res.set_icon(&path)
            .set("ProductName", "winlite")
            .set("FileDescription", "winlite - debloat reversible de Windows")
            .set("CompanyName", "jfvarela98")
            .set("LegalCopyright", "Copyright (c) 2026 jfvarela98. MIT")
            .set("OriginalFilename", "winlite.exe");
        res.compile().expect("recursos de Windows");
    }
}
