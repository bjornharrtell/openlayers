//! Observable ordered collection (port of `ol/Collection.js`).
use crate::events::{Event, EventTarget, ListenerKey};
use crate::object::{BaseObject, Value};

pub const ADD: &str = "add";
pub const REMOVE: &str = "remove";
pub const LENGTH: &str = "length";

#[derive(Clone, Debug, PartialEq)]
pub struct CollectionEventData<T> {
    pub element: T,
    pub index: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum CollectionError {
    IndexOutOfBounds(usize),
    Duplicate,
}

pub struct Collection<T: Clone + PartialEq> {
    array: Vec<T>,
    unique: bool,
    /// Holds the observable `length` property.
    pub object: BaseObject,
    pub events: EventTarget<CollectionEventData<T>>,
}

impl<T: Clone + PartialEq> Default for Collection<T> {
    fn default() -> Self {
        Self::new(Vec::new(), false).expect("empty collection is unique")
    }
}

impl<T: Clone + PartialEq> Collection<T> {
    pub fn new(array: Vec<T>, unique: bool) -> Result<Self, CollectionError> {
        if unique {
            for i in 0..array.len() {
                if array[..i].contains(&array[i]) {
                    return Err(CollectionError::Duplicate);
                }
            }
        }
        let mut c = Self {
            array,
            unique,
            object: BaseObject::new(),
            events: EventTarget::new(),
        };
        c.update_length();
        Ok(c)
    }

    fn update_length(&mut self) {
        self.object.set(LENGTH, self.array.len() as f64, false);
    }

    fn assert_unique(&self, elem: &T, except: Option<usize>) -> Result<(), CollectionError> {
        for (i, e) in self.array.iter().enumerate() {
            if e == elem && Some(i) != except {
                return Err(CollectionError::Duplicate);
            }
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.array.len()
    }

    pub fn is_empty(&self) -> bool {
        self.array.is_empty()
    }

    pub fn get_length(&self) -> usize {
        match self.object.get(LENGTH) {
            Some(Value::Number(n)) => *n as usize,
            _ => 0,
        }
    }

    pub fn get_array(&self) -> &[T] {
        &self.array
    }

    pub fn item(&self, index: usize) -> Option<&T> {
        self.array.get(index)
    }

    pub fn for_each(&self, mut f: impl FnMut(&T, usize)) {
        for (i, e) in self.array.iter().enumerate() {
            f(e, i);
        }
    }

    pub fn on(
        &mut self,
        type_: &str,
        f: impl FnMut(&mut Event<CollectionEventData<T>>) + 'static,
    ) -> ListenerKey {
        self.events.on(type_, f)
    }

    pub fn insert_at(&mut self, index: usize, elem: T) -> Result<(), CollectionError> {
        if index > self.array.len() {
            return Err(CollectionError::IndexOutOfBounds(index));
        }
        if self.unique {
            self.assert_unique(&elem, None)?;
        }
        self.array.insert(index, elem.clone());
        self.update_length();
        self.events.dispatch(
            ADD,
            CollectionEventData {
                element: elem,
                index,
            },
        );
        Ok(())
    }

    /// Append; returns the new length.
    pub fn push(&mut self, elem: T) -> Result<usize, CollectionError> {
        self.insert_at(self.array.len(), elem)?;
        Ok(self.array.len())
    }

    pub fn extend(&mut self, items: impl IntoIterator<Item = T>) -> Result<(), CollectionError> {
        for i in items {
            self.push(i)?;
        }
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        let n = self.array.len();
        if n == 0 {
            return None;
        }
        self.remove_at(n - 1)
    }

    /// Remove the first occurrence of `elem`.
    pub fn remove(&mut self, elem: &T) -> Option<T> {
        let i = self.array.iter().position(|e| e == elem)?;
        self.remove_at(i)
    }

    pub fn remove_at(&mut self, index: usize) -> Option<T> {
        if index >= self.array.len() {
            return None;
        }
        let prev = self.array.remove(index);
        self.update_length();
        self.events.dispatch(
            REMOVE,
            CollectionEventData {
                element: prev.clone(),
                index,
            },
        );
        Some(prev)
    }

    /// Replace the element at `index` (fires `remove` then `add`); appends
    /// when `index >= len`.
    pub fn set_at(&mut self, index: usize, elem: T) -> Result<(), CollectionError> {
        if index >= self.array.len() {
            return self.insert_at(index, elem);
        }
        if self.unique {
            self.assert_unique(&elem, Some(index))?;
        }
        let prev = std::mem::replace(&mut self.array[index], elem.clone());
        self.events.dispatch(
            REMOVE,
            CollectionEventData {
                element: prev,
                index,
            },
        );
        self.events.dispatch(
            ADD,
            CollectionEventData {
                element: elem,
                index,
            },
        );
        Ok(())
    }

    pub fn clear(&mut self) {
        while !self.array.is_empty() {
            self.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn logged() -> (Collection<i32>, Rc<RefCell<Vec<(String, i32, usize)>>>) {
        let mut c = Collection::<i32>::default();
        let log = Rc::new(RefCell::new(Vec::new()));
        for t in [ADD, REMOVE] {
            let l = log.clone();
            c.on(t, move |e| {
                l.borrow_mut()
                    .push((e.type_.clone(), e.data.element, e.data.index))
            });
        }
        (c, log)
    }

    #[test]
    fn push_pop_length() {
        let (mut c, log) = logged();
        assert_eq!(c.push(1), Ok(1));
        assert_eq!(c.push(2), Ok(2));
        assert_eq!(c.get_length(), 2);
        assert_eq!(c.pop(), Some(2));
        assert_eq!(c.get_length(), 1);
        assert_eq!(c.pop(), Some(1));
        assert_eq!(c.pop(), None);
        assert_eq!(log.borrow().len(), 4);
        assert_eq!(log.borrow()[0], ("add".to_string(), 1, 0));
        assert_eq!(log.borrow()[2], ("remove".to_string(), 2, 1));
    }

    #[test]
    fn insert_remove_bounds() {
        let (mut c, _) = logged();
        c.extend([1, 3]).unwrap();
        c.insert_at(1, 2).unwrap();
        assert_eq!(c.get_array(), &[1, 2, 3]);
        assert_eq!(c.insert_at(5, 9), Err(CollectionError::IndexOutOfBounds(5)));
        assert_eq!(c.remove(&2), Some(2));
        assert_eq!(c.remove(&42), None);
        assert_eq!(c.remove_at(10), None);
        assert_eq!(c.item(1), Some(&3));
    }

    #[test]
    fn set_at_fires_remove_then_add() {
        let (mut c, log) = logged();
        c.push(1).unwrap();
        log.borrow_mut().clear();
        c.set_at(0, 5).unwrap();
        assert_eq!(
            *log.borrow(),
            vec![("remove".to_string(), 1, 0), ("add".to_string(), 5, 0)]
        );
        assert_eq!(c.get_length(), 1);
        // past the end goes through insert_at, which rejects it
        assert_eq!(c.set_at(3, 7), Err(CollectionError::IndexOutOfBounds(3)));
        c.set_at(1, 7).unwrap();
        assert_eq!(c.get_array(), &[5, 7]);
    }

    #[test]
    fn unique() {
        let mut c = Collection::new(vec![1, 2], true).unwrap();
        assert_eq!(c.push(1), Err(CollectionError::Duplicate));
        assert_eq!(c.set_at(0, 1), Ok(()));
        assert_eq!(c.set_at(0, 2), Err(CollectionError::Duplicate));
        assert!(Collection::new(vec![1, 1], true).is_err());
    }

    #[test]
    fn length_property_event() {
        let mut c = Collection::<i32>::default();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s = seen.clone();
        c.object.on("change:length", move |e| {
            s.borrow_mut().push(e.data.old_value.clone())
        });
        c.push(1).unwrap();
        assert_eq!(*seen.borrow(), vec![Some(Value::Number(0.0))]);
    }

    #[test]
    fn clear_and_for_each() {
        let (mut c, _) = logged();
        c.extend([1, 2, 3]).unwrap();
        let mut sum = 0;
        c.for_each(|e, i| sum += e * (i as i32 + 1));
        assert_eq!(sum, 14);
        c.clear();
        assert!(c.is_empty());
        assert_eq!(c.get_length(), 0);
    }
}
