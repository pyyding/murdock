macro_rules! routes {
    ($($method:ident $path:literal $($asks:literal)? $(: $sent:ty)? => $heard:ty;)*) => {
        pub const ROUTES: &[(&str, &str)] = &[$((stringify!($method), $path)),*];

        pub(in crate::remote) fn keeps(path: &str, body: &str) -> Option<bool> {
            match path {
                $($path => Some($crate::remote::contract::table::is::<$heard>(body)),)*
                _ => None,
            }
        }

        #[allow(dead_code)]
        pub(in crate::remote) fn asks(path: &str) -> &'static str {
            match path {
                $($path => concat!($($asks)?),)*
                _ => "",
            }
        }

        #[cfg(test)]
        pub(in crate::remote) fn table() -> Vec<$crate::remote::contract::table::Route> {
            use $crate::remote::contract::table::{Route, Type};
            vec![$(Route {
                method: stringify!($method),
                path: $path,
                asks: asks($path),
                sent: None$(.or(Some(Type::of::<$sent>())))?,
                heard: Type::of::<$heard>(),
            }),*]
        }
    };
}
pub(in crate::remote) use routes;

pub(in crate::remote) fn is<T: serde::Serialize + serde::de::DeserializeOwned>(body: &str) -> bool {
    let Ok(said) = serde_json::from_str::<serde_json::Value>(body) else { return false };
    serde_json::from_str::<T>(body).is_ok_and(|read| serde_json::to_value(read).is_ok_and(|v| v == said))
}

#[cfg(test)]
pub(in crate::remote) struct Route {
    pub method: &'static str,
    pub path: &'static str,
    pub asks: &'static str,
    pub sent: Option<Type>,
    pub heard: Type,
}

#[cfg(test)]
pub(in crate::remote) struct Type {
    pub name: String,
    pub through: fn(&serde_json::Value) -> Result<serde_json::Value, String>,
}

#[cfg(test)]
impl Type {
    pub fn of<T: ts_rs::TS + serde::Serialize + serde::de::DeserializeOwned>() -> Type {
        Type {
            name: T::name(&ts_rs::Config::new()),
            through: |v| {
                let read: T = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
                serde_json::to_value(read).map_err(|e| e.to_string())
            },
        }
    }
}
