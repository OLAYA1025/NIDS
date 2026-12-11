//! Dominio del NIDS: las reglas del negocio, sin base de datos, sin HTTP y sin
//! ficheros. Todo lo de aquí se prueba con tests unitarios rápidos.

/// Declara un `enum` cuyos valores se escriben como texto fijo (en el contrato,
/// en la base de datos y en la API). Genera `as_str`, `ALL` y `FromStr`.
///
/// Es una *macro* (`macro_rules!`): código que escribe código al compilar. Así
/// no repetimos la misma conversión texto <-> enum para cada tipo.
macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            /// Todos los valores posibles, en el orden en que se declaran.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// El texto con el que se escribe este valor.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }

        impl std::str::FromStr for $name {
            type Err = $crate::UnknownValue;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                match s {
                    $($text => Ok($name::$variant),)+
                    other => Err($crate::UnknownValue {
                        kind: stringify!($name),
                        value: other.to_owned(),
                    }),
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

pub mod alert;
pub mod auth;
pub mod contract;
pub mod health;
pub mod ingest;
pub mod network;
pub mod query;
pub mod traffic;

/// Un texto que no corresponde a ningún valor conocido de un `enum`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownValue {
    pub kind: &'static str,
    pub value: String,
}

impl std::fmt::Display for UnknownValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "valor desconocido para {}: {:?}", self.kind, self.value)
    }
}

impl std::error::Error for UnknownValue {}
