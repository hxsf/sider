//! Saved definitions and per-invocation template values are different types.
//! Only the catalog is serializable by the storage layer.
pub mod catalog;
pub mod pattern;

use catalog::Definition;
use std::sync::Arc;
use zeroize::Zeroize;

pub(crate) fn builtins() -> Vec<Arc<Definition>> {
    [
        ("Markdown 链接", "[{{标题|md}}]({{内容|url}})"),
        ("日期摘录", "{{日期}} · {{主题=摘录}}\n{{内容}}"),
        ("待办事项", "- [ ] {{任务}}\n  {{备注?}}"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, body))| {
        Arc::new(Definition {
            id: 0,
            revision: i as u64 + 1,
            name: name.into(),
            body: body.into(),
        })
    })
    .collect()
}

#[derive(Clone)]
pub(crate) struct Fill {
    pub definition: Arc<Definition>,
    pub values: Vec<Option<String>>,
    pub date: String,
}

impl Drop for Fill {
    fn drop(&mut self) {
        for v in self.values.iter_mut().flatten() {
            v.zeroize();
        }
    }
}

impl Fill {
    pub(crate) fn render(&self, input: &str) -> Result<String, &'static str> {
        let template = pattern::parse(&self.definition.body)?;
        template.render(input, &self.date, &self.values)
    }
}

/// One local calendar date per panel session. The immutable value also travels
/// to the computation worker, so crossing midnight cannot change a preview.
pub(crate) fn local_date() -> String {
    #[cfg(unix)]
    {
        let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
        // SAFETY: no global output pointer. localtime_r fills our stack buffer
        // on success and its contents are read only after checking the return.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            if now == -1 || libc::localtime_r(&now, local.as_mut_ptr()).is_null() {
                return String::new();
            }
            let tm = local.assume_init();
            format!(
                "{:04}-{:02}-{:02}",
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday
            )
        }
    }
    #[cfg(windows)]
    {
        let mut time = windows_sys::Win32::Foundation::SYSTEMTIME::default();
        // SAFETY: the output lives throughout this synchronous call.
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
        }
        format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay)
    }
}
