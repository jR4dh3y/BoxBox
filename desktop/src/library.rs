//! System libraries opened at run time, so the app starts without them and a
//! preview or action that needs one says it is missing instead.

pub(crate) struct Library(libloading::Library);

impl Library {
    /// The first of `names` the dynamic loader finds; on Windows, only in System32.
    pub(crate) fn open(names: &[&str]) -> Result<Self, String> {
        let mut last = String::new();
        for name in names {
            // SAFETY: these are system C libraries whose initialisers have no
            // preconditions; none is loaded with symbols of our own.
            #[cfg(unix)]
            let library = unsafe { libloading::Library::new(name) };
            // SAFETY: as above; a DLL beside the app cannot stand in for the system's.
            #[cfg(windows)]
            let library = unsafe { libloading::os::windows::Library::load_with_flags(name, libloading::os::windows::LOAD_LIBRARY_SEARCH_SYSTEM32) }.map(Into::into);
            match library {
                Ok(library) => return Ok(Self(library)),
                Err(error) => last = error.to_string(),
            }
        }
        Err(last)
    }

    /// # Safety
    /// `T` must be the C type of `symbol`, and the value must not outlive `self`.
    pub(crate) unsafe fn get<T: Copy>(&self, symbol: &str) -> Result<T, String> {
        // SAFETY: the caller promises `T` is the symbol's type.
        unsafe { self.0.get::<T>(symbol.as_bytes()) }.map(|symbol| *symbol).map_err(|error| format!("{symbol}: {error}"))
    }
}

/// A struct of C functions named after their symbols, with a `load` that
/// looks each one up in a [`Library`] the struct keeps open.
macro_rules! functions {
    ($vis:vis struct $name:ident { $($symbol:ident: fn($($arg:ty),* $(,)?) $(-> $ret:ty)?,)* }) => {
        $vis struct $name {
            _library: $crate::library::Library,
            $($symbol: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl $name {
            fn load(names: &[&str]) -> Result<Self, String> {
                let library = $crate::library::Library::open(names)?;
                // SAFETY: each field's type is the C declaration of the symbol it is
                // named after, and the struct keeps the library open as long as it lives.
                unsafe {
                    Ok(Self {
                        $($symbol: library.get(stringify!($symbol))?,)*
                        _library: library,
                    })
                }
            }
        }
    };
}

pub(crate) use functions;
