//! Crea el archivo de recursos (icono, manifiesto y versión) sin depender de rc.exe ni windres.
use std::{env, fs, path::Path};

fn align(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn entry(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    out.extend(0x1030u16.to_le_bytes());
    out.extend(if kind == 0 { 0u16 } else { 0x0409 }.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    align(out);
}

/// Bloque anidado de VERSIONINFO: longitud, longitud del valor, tipo, clave, valor, hijos.
fn block(key: &str, text: bool, value_len: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(key.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    align(&mut b);
    b.extend(value);
    for c in children {
        align(&mut b);
        b.extend(c);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}

fn version(ver: [u16; 4]) -> Vec<u8> {
    let hi = (ver[0] as u32) << 16 | ver[1] as u32;
    let lo = (ver[2] as u32) << 16 | ver[3] as u32;
    let fixed: Vec<u8> = [0xFEEF04BD, 0x10000, hi, lo, hi, lo, 0x3F, 0, 0x40004, 1, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let number = env::var("CARGO_PKG_VERSION").unwrap();
    let strings: Vec<_> = [
        ("FileDescription", "SpecterSound"),
        ("ProductName", "SpecterSound"),
        ("InternalName", "SpecterSound"),
        ("OriginalFilename", "SpecterSound.exe"),
        ("FileVersion", &number),
        ("ProductVersion", &number),
    ]
    .iter()
    .map(|(k, v)| {
        let v: Vec<u16> = v.encode_utf16().chain([0]).collect();
        let bytes: Vec<u8> = v.iter().flat_map(|c| c.to_le_bytes()).collect();
        block(k, true, v.len() as u16, &bytes, &[])
    })
    .collect();
    let table = block("040904b0", true, 0, &[], &strings);
    let translation = block("Translation", false, 4, &[0x09, 0x04, 0xb0, 0x04], &[]);
    block(
        "VS_VERSION_INFO",
        false,
        fixed.len() as u16,
        &fixed,
        &[
            block("StringFileInfo", true, 0, &[], &[table]),
            block("VarFileInfo", true, 0, &[], &[translation]),
        ],
    )
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    let ico = fs::read("assets/icon.ico").expect("falta assets/icon.ico");
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut res = Vec::new();
    entry(&mut res, 0, 0, &[]);
    let mut group = ico[..6].to_vec();
    for i in 0..count {
        let e = &ico[6 + 16 * i as usize..][..16];
        let at = |o: usize| u32::from_le_bytes(e[o..o + 4].try_into().unwrap()) as usize;
        entry(&mut res, 3, i + 1, &ico[at(12)..at(12) + at(8)]);
        group.extend(&e[..12]);
        group.extend((i + 1).to_le_bytes());
    }
    entry(&mut res, 14, 1, &group);
    entry(&mut res, 24, 1, &fs::read("assets/app.manifest").unwrap());
    let num = |k: &str| env::var(k).unwrap().parse::<u16>().unwrap();
    entry(
        &mut res,
        16,
        1,
        &version([num("CARGO_PKG_VERSION_MAJOR"), num("CARGO_PKG_VERSION_MINOR"), num("CARGO_PKG_VERSION_PATCH"), 0]),
    );
    let path = Path::new(&env::var("OUT_DIR").unwrap()).join("app.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
