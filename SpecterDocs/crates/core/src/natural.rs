//! Orden natural como el del Explorador: "img2" < "img10".
use std::cmp::Ordering;

/// Compara dos cadenas (ya en minúsculas) tratando las rachas de dígitos como números.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let nb = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let (da, db) = (&a[..na], &b[..nb]);
                // Quitar ceros a la izquierda y comparar por longitud y luego lexicográficamente:
                // funciona con números de cualquier tamaño sin desbordar.
                let ta = trim_zeros(da);
                let tb = trim_zeros(db);
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
                // "01" y "1" valen lo mismo: desempata el que tenga menos ceros.
                let ord = na.cmp(&nb);
                if ord != Ordering::Equal {
                    return ord;
                }
                a = &a[na..];
                b = &b[nb..];
            }
            (Some(_), Some(_)) => {
                // Avanzar por caracteres UTF-8 completos para no partir acentos.
                let ca = next_char(a);
                let cb = next_char(b);
                let ord = ca.0.cmp(&cb.0);
                if ord != Ordering::Equal {
                    return ord;
                }
                a = &a[ca.1..];
                b = &b[cb.1..];
            }
        }
    }
}

fn trim_zeros(d: &[u8]) -> &[u8] {
    let z = d.iter().take_while(|&&c| c == b'0').count();
    &d[z.min(d.len().saturating_sub(1))..]
}

fn next_char(s: &[u8]) -> (char, usize) {
    // Las entradas vienen de `String`, así que siempre son UTF-8 válido.
    let len = match s[0] {
        b if b < 0x80 => 1,
        b if b >> 5 == 0b110 => 2,
        b if b >> 4 == 0b1110 => 3,
        _ => 4,
    }
    .min(s.len());
    let c = std::str::from_utf8(&s[..len]).ok().and_then(|t| t.chars().next()).unwrap_or('\u{FFFD}');
    (c, len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeros_como_numeros() {
        let mut v = vec!["img10", "img2", "img1", "img02", "img"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["img", "img1", "img2", "img02", "img10"]);
    }

    #[test]
    fn numeros_enormes_no_desbordan() {
        assert_eq!(natural_cmp("a99999999999999999999999", "a100000000000000000000000"), Ordering::Less);
    }

    #[test]
    fn acentos() {
        assert_eq!(natural_cmp("árbol", "árbol"), Ordering::Equal);
        assert_ne!(natural_cmp("año", "ano"), Ordering::Equal);
    }
}
