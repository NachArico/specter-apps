//! Permite compilar con Rust GNU recién instalado, sin MinGW ni Visual Studio.
//!
//! El mismo programa se instala con dos nombres, y ambos delegan en el `rust-lld` de rustup:
//! - `dlltool.exe`: crea librerías de importación. El que trae rustup necesita un
//!   ensamblador (`as.exe`) que rustup no incluye.
//! - `ld.exe`: enlaza. El `ld` de GNU mezcla mal esas librerías y corrompe la tabla de
//!   importaciones del ejecutable.
use std::{env, path::PathBuf, process::{Command, exit}};

fn main() {
    let me = env::args().next().unwrap_or_default().to_lowercase();
    let lld = PathBuf::from(env::var_os("SPECTER_LLD").expect("falta SPECTER_LLD"));
    let mut cmd = Command::new(lld);
    if me.contains("dlltool") {
        let (mut def, mut out, mut dll) = (String::new(), String::new(), String::new());
        let mut args = env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "-d" => def = args.next().unwrap_or_default(),
                "-l" => out = args.next().unwrap_or_default(),
                "-D" => dll = args.next().unwrap_or_default(),
                "-m" | "--temp-prefix" => drop(args.next()),
                _ => {}
            }
        }
        // rustc pasa el nombre de la DLL con -D; LLD lo espera dentro del propio .def.
        let body = std::fs::read_to_string(&def).expect("no se pudo leer el .def");
        let def = format!("{def}.lld.def");
        std::fs::write(&def, format!("LIBRARY \"{dll}\"\n{body}")).expect("no se pudo escribir el .def");
        cmd.args(["-flavor", "link", "/lib", "/nologo", "/machine:x64"])
            .arg(format!("/def:{def}"))
            .arg(format!("/out:{out}"));
    } else {
        cmd.args(["-flavor", "gnu"]).args(env::args_os().skip(1));
    }
    match cmd.status() {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("no se pudo ejecutar rust-lld: {e}");
            exit(1)
        }
    }
}
