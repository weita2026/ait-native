//! Invocation-scoped native diagnostics, independent of frontend serialization.
use crate::json_support::JsonValue;
use std::cell::RefCell;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct NativeDiagnostic {
    pub level: &'static str,
    pub phase: String,
    pub message: String,
    pub details: Option<JsonValue>,
}

pub type NativeDiagnosticSink = Arc<dyn Fn(&NativeDiagnostic) -> Result<(), String> + Send + Sync>;

thread_local! { static SINKS:RefCell<Vec<NativeDiagnosticSink>>=const {RefCell::new(Vec::new())}; }

struct SinkGuard;
impl Drop for SinkGuard {
    fn drop(&mut self) {
        SINKS.with(|sinks| {
            sinks.borrow_mut().pop();
        });
    }
}

pub fn with_sink<T>(sink: NativeDiagnosticSink, operation: impl FnOnce() -> T) -> T {
    SINKS.with(|sinks| sinks.borrow_mut().push(sink));
    let _guard = SinkGuard;
    operation()
}

pub fn is_scoped() -> bool {
    SINKS.with(|sinks| !sinks.borrow().is_empty())
}

pub fn current_sink() -> Option<NativeDiagnosticSink> {
    SINKS.with(|sinks| sinks.borrow().last().cloned())
}

pub fn replace_current_sink(sink: NativeDiagnosticSink) {
    SINKS.with(|sinks| {
        if let Some(current) = sinks.borrow_mut().last_mut() {
            *current = sink;
        }
    });
}

pub fn emit(event: NativeDiagnostic) {
    let sink = SINKS.with(|sinks| sinks.borrow().last().cloned());
    if let Some(sink) = sink {
        let _ = sink(&event);
    } else if let Some(details) = event.details {
        eprintln!("{}: {details}", event.message);
    } else {
        eprintln!("{}", event.message);
    }
}

#[macro_export]
macro_rules! native_diagnostic {
    ($level:expr,$phase:expr,$($message:tt)*)=>{
        $crate::diagnostics::emit($crate::diagnostics::NativeDiagnostic {
            level:$level,phase:$phase.to_string(),message:format!($($message)*),details:None,
        })
    };
}
