use anyhow::{Result, ensure};
use jni::{
    JavaVM,
    objects::{GlobalRef, JObject, JString},
};
use std::{
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::OnceLock,
};
thread_local! {
    static BACKGROUND:std::cell::OnceCell<Box<dyn Fn()>>=std::cell::OnceCell::new();
}
pub fn on_background(f: impl Fn() + 'static) {
    BACKGROUND.with(|slot| {
        let _ = slot.set(Box::new(f));
    });
}
struct Context {
    vm: JavaVM,
    activity: GlobalRef,
    lib: PathBuf,
    home: PathBuf,
}
static CTX: OnceLock<Context> = OnceLock::new();
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()).unwrap() };
    let (activity, lib) = {
        let mut env = vm.attach_current_thread().unwrap();
        let obj = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        let activity = env.new_global_ref(&obj).unwrap();
        let path = JString::from(
            env.call_method(&obj, "libraryPath", "()Ljava/lang/String;", &[])
                .unwrap()
                .l()
                .unwrap(),
        );
        let lib: String = env.get_string(&path).unwrap().into();
        (activity, PathBuf::from(lib))
    };
    let home = app.internal_data_path().unwrap();
    let _ = CTX.set(Context {
        vm,
        activity,
        lib,
        home,
    });
    use slint::android::android_activity::{MainEvent, PollEvent};
    slint::android::init_with_event_listener(app, |event| {
        if matches!(
            event,
            PollEvent::Main(MainEvent::LostFocus | MainEvent::Pause)
        ) {
            BACKGROUND.with(|slot| {
                if let Some(hide) = slot.get() {
                    hide()
                }
            });
        }
    })
    .unwrap();
    super::main().unwrap();
}
pub fn home() -> PathBuf {
    CTX.get().unwrap().home.clone()
}
pub fn binary() -> PathBuf {
    CTX.get().unwrap().lib.join("libxray.so")
}
pub struct Tunnel;
impl Drop for Tunnel {
    fn drop(&mut self) {
        let c = CTX.get().unwrap();
        if let Ok(mut env) = c.vm.attach_current_thread() {
            let _ = env.call_method(&c.activity, "stopVpn", "()V", &[]);
        }
    }
}
pub fn prepare(cmd: &mut Command, mtu: u16) -> Result<(Tunnel, OwnedFd)> {
    let c = CTX.get().unwrap();
    let mut env = c.vm.attach_current_thread()?;
    let fd = env
        .call_method(
            &c.activity,
            "openVpn",
            "(I)I",
            &[jni::objects::JValue::Int(mtu as i32)],
        )?
        .i()?;
    ensure!(fd >= 0, "Нет разрешения на VPN или интерфейс недоступен");
    let file = unsafe { OwnedFd::from_raw_fd(fd) };
    let fd = file.as_raw_fd();
    cmd.env("XRAY_TUN_FD", fd.to_string());
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }

            Ok(())
        });
    }
    bind_lifetime(cmd);
    Ok((Tunnel, file))
}

pub fn bind_lifetime(cmd: &mut Command) {
    let parent = std::process::id() as libc::pid_t;
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::getppid() != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}
