use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Default)]
pub(super) struct Extensions(Mutex<BTreeMap<TypeId, Arc<dyn Any + Send + Sync>>>);

impl Extensions {
    pub(super) fn get_or_default<T: Any + Default + Send + Sync>(&self) -> Arc<T> {
        let mut values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let slot = values.entry(TypeId::of::<T>()).or_insert_with(|| Arc::new(T::default()));
        match Arc::clone(slot).downcast::<T>() {
            Ok(value) => value,
            Err(_) => {
                let value = Arc::new(T::default());
                *slot = value.clone();
                value
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[derive(Default)]
    struct Counter(AtomicU32);

    #[derive(Default)]
    struct Other(u8);

    #[test]
    fn one_value_per_type_made_once() {
        let e = Extensions::default();
        e.get_or_default::<Counter>().0.fetch_add(2, Ordering::Relaxed);
        e.get_or_default::<Counter>().0.fetch_add(3, Ordering::Relaxed);
        assert_eq!(e.get_or_default::<Counter>().0.load(Ordering::Relaxed), 5);
        assert_eq!(e.get_or_default::<Other>().0, 0);
        assert!(Arc::ptr_eq(&e.get_or_default::<Other>(), &e.get_or_default::<Other>()));
        assert_eq!(Extensions::default().get_or_default::<Counter>().0.load(Ordering::Relaxed), 0);
    }
}
