//! Lado de la app: lanza y vigila un proceso auxiliar. Si muere o se cuelga,
//! se relanza en la siguiente petición sin que la ventana lo note.
use std::io::BufReader;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

use crossbeam_channel::Sender;

use crate::protocol::{Request, Response, Role, read_frame, write_frame};

pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug)]
pub enum HostEvent {
    Response { role: Role, epoch: u64, response: Response },
    /// El auxiliar terminó (se cerró, reventó o lo matamos). Lo pendiente no llegará.
    Died { role: Role, epoch: u64 },
}

struct Live {
    child: Child,
    stdin: ChildStdin,
    epoch: u64,
}

pub struct ShellHost {
    role: Role,
    exe: PathBuf,
    live: Mutex<Option<Live>>,
    next_epoch: Mutex<u64>,
    events: Sender<HostEvent>,
    wake: Waker,
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl ShellHost {
    pub fn new(role: Role, events: Sender<HostEvent>, wake: Waker) -> Arc<Self> {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("specterdocs.exe"));
        Arc::new(Self { role, exe, live: Mutex::new(None), next_epoch: Mutex::new(1), events, wake })
    }

    /// Envía una petición, lanzando el auxiliar si hace falta. Reintenta una vez
    /// con un proceso nuevo si el actual ya no responde.
    pub fn send(&self, req: &Request) -> std::io::Result<()> {
        for _ in 0..2 {
            let mut guard = self.live.lock().unwrap();
            if guard.is_none() {
                *guard = Some(self.spawn()?);
            }
            let live = guard.as_mut().unwrap();
            match write_frame(&mut live.stdin, req) {
                Ok(()) => return Ok(()),
                Err(_) => {
                    let mut dead = guard.take().unwrap();
                    let _ = dead.child.kill();
                }
            }
        }
        Err(std::io::Error::other("el proceso auxiliar no responde"))
    }

    /// PID del auxiliar actual (para cederle el primer plano al abrir menús).
    pub fn pid(&self) -> Option<u32> {
        self.live.lock().unwrap().as_ref().map(|l| l.child.id())
    }

    pub fn epoch(&self) -> Option<u64> {
        self.live.lock().unwrap().as_ref().map(|l| l.epoch)
    }

    /// Mata el auxiliar (p. ej. porque una extensión lo ha colgado). El siguiente
    /// `send` lanzará uno nuevo.
    pub fn restart(&self) {
        if let Some(mut l) = self.live.lock().unwrap().take() {
            let _ = l.child.kill();
            let _ = l.child.wait();
        }
    }

    /// Lanza el auxiliar ya, para que el primer uso no espere.
    pub fn warm_up(&self) {
        let mut guard = self.live.lock().unwrap();
        if guard.is_none() {
            *guard = self.spawn().ok();
        }
    }

    fn spawn(&self) -> std::io::Result<Live> {
        let mut child = Command::new(&self.exe)
            .arg("--shell-host")
            .arg(self.role.arg())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let stdin = child.stdin.take().ok_or_else(|| std::io::Error::other("sin stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| std::io::Error::other("sin stdout"))?;
        let epoch = {
            let mut e = self.next_epoch.lock().unwrap();
            *e += 1;
            *e
        };
        let (role, events, wake) = (self.role, self.events.clone(), self.wake.clone());
        std::thread::Builder::new().name(format!("ferrite-host-{}", role.arg())).spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Ok(response) = read_frame::<_, Response>(&mut r) {
                if events.send(HostEvent::Response { role, epoch, response }).is_err() {
                    return;
                }
                wake();
            }
            let _ = events.send(HostEvent::Died { role, epoch });
            wake();
        })?;
        Ok(Live { child, stdin, epoch })
    }
}

impl Drop for ShellHost {
    fn drop(&mut self) {
        // Cerrar stdin basta: el auxiliar `ops` termina sus copias y sale solo.
        if let Some(l) = self.live.get_mut().unwrap().take() {
            drop(l.stdin);
            if self.role == Role::Icons {
                let mut c = l.child;
                let _ = c.kill();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Habla con el `specterdocs.exe` compilado (FERRITE_EXE=ruta) como lo haría la app.
    #[test]
    fn auxiliar_de_iconos_responde() {
        let Ok(exe) = std::env::var("FERRITE_EXE") else { return };
        let (tx, rx) = crossbeam_channel::unbounded();
        let host = Arc::new(ShellHost { role: Role::Icons, exe: exe.into(), live: Mutex::new(None), next_epoch: Mutex::new(1), events: tx, wake: Arc::new(|| {}) });
        host.send(&Request::Icon { key: ".txt".into(), path: "x.txt".into(), is_dir: false, by_type: true }).unwrap();
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(HostEvent::Response { response: Response::Icon { type_name, image, .. }, .. }) => {
                eprintln!("OK tipo={type_name} img={}", image.is_some());
            }
            other => panic!("{other:?}"),
        }
    }
}
