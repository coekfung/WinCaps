use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::*,
        Security::{Authorization::ConvertSidToStringSidW, *},
        System::{Com::*, TaskScheduler::*, Threading::*, Variant::VARIANT},
    },
    core::*,
};

struct Com;
impl Com {
    fn new() -> Result<Self> {
        // SAFETY: Each caller balances successful initialization on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        }
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: This guard balances a successful CoInitializeEx call.
        unsafe {
            CoUninitialize();
        }
    }
}

fn user_sid() -> Result<String> {
    // SAFETY: The token buffer is aligned and sized by Windows; allocated SID text is freed.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut bytes = 0;
        let _ = GetTokenInformation(*token, TokenUser, None, 0, &mut bytes);
        if bytes == 0 {
            return Err(Error::from_thread());
        }
        let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        GetTokenInformation(
            *token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            bytes,
            &mut bytes,
        )?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let result = text
            .to_string()
            .map_err(|_| Error::new(E_FAIL, "Invalid user SID"));
        LocalFree(Some(HLOCAL(text.0.cast())));
        result
    }
}

fn missing(error: &Error) -> bool {
    [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
        .iter()
        .any(|code| error.code() == HRESULT::from_win32(code.0))
}

fn service() -> Result<ITaskService> {
    // SAFETY: The caller holds a COM guard for the lifetime of returned interfaces.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let empty = VARIANT::default();
        service.Connect(&empty, &empty, &empty, &empty)?;
        Ok(service)
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn definition(sid: &str, executable: &str, enabled: bool) -> String {
    let sid = escape(sid);
    let executable = escape(executable);
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Start WinCaps when its user logs on.</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{sid}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="User"><UserId>{sid}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><Enabled>{enabled}</Enabled><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>6</Priority></Settings>
<Actions Context="User"><Exec><Command>{executable}</Command></Exec></Actions>
</Task>"#
    )
}

pub fn enabled() -> Result<bool> {
    Ok(status()?.unwrap_or(false))
}

fn status() -> Result<Option<bool>> {
    let _com = Com::new()?;
    let sid = user_sid()?;
    // SAFETY: All interfaces are used on their initializing thread.
    unsafe {
        let result = service()?
            .GetFolder(&BSTR::from("\\WinCaps"))
            .and_then(|folder| folder.GetTask(&BSTR::from(format!("Autorun for {sid}"))))
            .and_then(|task| task.Enabled());
        match result {
            Ok(enabled) => Ok(Some(enabled.as_bool())),
            Err(error) if missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

fn register(enabled: bool) -> Result<()> {
    let _com = Com::new()?;
    let sid = user_sid()?;
    let executable = std::env::current_exe().map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    let executable = executable
        .to_str()
        .ok_or_else(|| Error::new(E_INVALIDARG, "Executable path is not valid Unicode"))?;
    // SAFETY: COM is initialized and all task data belongs to the current user.
    unsafe {
        let service = service()?;
        let folder = match service.GetFolder(&BSTR::from("\\WinCaps")) {
            Ok(folder) => folder,
            Err(error) if missing(&error) => service
                .GetFolder(&BSTR::from("\\"))?
                .CreateFolder(&BSTR::from("WinCaps"), &VARIANT::default())?,
            Err(error) => return Err(error),
        };
        let task = folder.RegisterTask(
            &BSTR::from(format!("Autorun for {sid}")),
            &BSTR::from(definition(&sid, executable, enabled)),
            TASK_CREATE_OR_UPDATE.0,
            &VARIANT::from(sid.as_str()),
            &VARIANT::default(),
            TASK_LOGON_INTERACTIVE_TOKEN,
            &VARIANT::from(format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{sid})").as_str()),
        )?;
        if task.Enabled()?.as_bool() != enabled {
            return Err(Error::new(
                E_FAIL,
                "Startup task state could not be verified",
            ));
        }
        Ok(())
    }
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    if enabled { register(true) } else { remove() }
}

fn remove() -> Result<()> {
    let _com = Com::new()?;
    let sid = user_sid()?;
    // SAFETY: Only this user's named task is removed; other users' tasks remain intact.
    unsafe {
        let result = service()?
            .GetFolder(&BSTR::from("\\WinCaps"))
            .and_then(|folder| folder.DeleteTask(&BSTR::from(format!("Autorun for {sid}")), 0));
        match result {
            Err(error) if missing(&error) => Ok(()),
            result => result,
        }
    }
}

pub fn refresh() -> Result<()> {
    if let Some(enabled) = status()? {
        register(enabled)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_definition_escapes_paths_and_preserves_disabled_state() {
        let xml = definition("S-1-5-21-123", r#"C:\A&B\<tools>\"test".exe"#, false);
        assert!(xml.contains(r#"C:\A&amp;B\&lt;tools&gt;\&quot;test&quot;.exe"#));
        assert!(xml.contains("<Enabled>false</Enabled>"));
        assert!(!xml.contains("<Delay>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;

    #[test]
    #[ignore = "Creates and removes an isolated scheduled task for the current user"]
    fn scheduled_task_lifecycle() -> Result<()> {
        let _com = Com::new()?;
        let sid = user_sid()?;
        let executable = std::env::current_exe().unwrap();
        let name = BSTR::from(format!("WinCaps-test-{}", std::process::id()));
        // SAFETY: The isolated folder is owned by this test and removed on every exit path.
        unsafe {
            let service = service().inspect_err(|e| eprintln!("Connect: {e}"))?;
            let root = service
                .GetFolder(&BSTR::from("\\"))
                .inspect_err(|e| eprintln!("Root folder: {e}"))?;
            let folder = root
                .CreateFolder(&name, &VARIANT::default())
                .inspect_err(|e| eprintln!("Create folder: {e}"))?;
            struct Cleanup(ITaskFolder, ITaskFolder, BSTR);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    // SAFETY: Only the isolated test task and folder are deleted.
                    unsafe {
                        let _ = self.1.DeleteTask(&BSTR::from("Test"), 0);
                        let _ = self.0.DeleteFolder(&self.2, 0);
                    }
                }
            }
            let _cleanup = Cleanup(root, folder.clone(), name);
            for enabled in [true, false] {
                let task = folder.RegisterTask(
                    &BSTR::from("Test"),
                    &BSTR::from(definition(&sid, executable.to_str().unwrap(), enabled)),
                    TASK_CREATE_OR_UPDATE.0,
                    &VARIANT::from(sid.as_str()),
                    &VARIANT::default(),
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &VARIANT::from(format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{sid})").as_str()),
                )?;
                assert_eq!(task.Enabled()?.as_bool(), enabled);
                assert_eq!(
                    folder.GetTask(&BSTR::from("Test"))?.Enabled()?.as_bool(),
                    enabled
                );
            }
            folder.DeleteTask(&BSTR::from("Test"), 0)?;
            assert!(missing(&folder.GetTask(&BSTR::from("Test")).unwrap_err()));
        }
        Ok(())
    }
}
