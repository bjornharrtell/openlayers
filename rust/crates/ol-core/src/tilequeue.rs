//! Priority queue and tile queue (ports of `ol/structs/PriorityQueue.js`
//! and `ol/TileQueue.js`).
use std::collections::HashSet;

/// Priority meaning "do not queue / remove".
pub const DROP: f64 = f64::INFINITY;

/// Min-heap keyed by a priority function (lowest priority value first).
pub struct PriorityQueue<T> {
    priority_fn: Box<dyn FnMut(&T) -> f64>,
    key_fn: Box<dyn Fn(&T) -> String>,
    elements: Vec<T>,
    priorities: Vec<f64>,
    queued: HashSet<String>,
}

impl<T> PriorityQueue<T> {
    pub fn new(
        priority_fn: impl FnMut(&T) -> f64 + 'static,
        key_fn: impl Fn(&T) -> String + 'static,
    ) -> Self {
        Self {
            priority_fn: Box::new(priority_fn),
            key_fn: Box::new(key_fn),
            elements: Vec::new(),
            priorities: Vec::new(),
            queued: HashSet::new(),
        }
    }

    pub fn clear(&mut self) {
        self.elements.clear();
        self.priorities.clear();
        self.queued.clear();
    }

    pub fn count(&self) -> usize {
        self.elements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }

    pub fn is_key_queued(&self, key: &str) -> bool {
        self.queued.contains(key)
    }

    pub fn is_queued(&self, e: &T) -> bool {
        self.is_key_queued(&(self.key_fn)(e))
    }

    /// Remove and return the element with the lowest priority value.
    pub fn dequeue(&mut self) -> Option<T> {
        if self.elements.is_empty() {
            return None;
        }
        let element = if self.elements.len() == 1 {
            self.priorities.clear();
            self.elements.pop().unwrap()
        } else {
            let last = self.elements.pop().unwrap();
            let lp = self.priorities.pop().unwrap();
            let first = std::mem::replace(&mut self.elements[0], last);
            self.priorities[0] = lp;
            self.sift_up(0);
            first
        };
        self.queued.remove(&(self.key_fn)(&element));
        Some(element)
    }

    /// Returns whether the element was added. Elements whose priority is
    /// `DROP`, or whose key is already queued, are not added.
    pub fn enqueue(&mut self, element: T) -> bool {
        let key = (self.key_fn)(&element);
        if self.queued.contains(&key) {
            return false;
        }
        let priority = (self.priority_fn)(&element);
        if priority == DROP {
            return false;
        }
        self.elements.push(element);
        self.priorities.push(priority);
        self.queued.insert(key);
        let last = self.elements.len() - 1;
        self.sift_down(0, last);
        true
    }

    fn sift_up(&mut self, mut index: usize) {
        let count = self.elements.len();
        let start = index;
        // Move the hole down to a leaf, then sift the value back up.
        let priority = self.priorities[index];
        while index < count >> 1 {
            let l = index * 2 + 1;
            let r = index * 2 + 2;
            let child = if r < count && self.priorities[r] < self.priorities[l] {
                r
            } else {
                l
            };
            self.elements.swap(index, child);
            self.priorities[index] = self.priorities[child];
            index = child;
        }
        self.priorities[index] = priority;
        self.sift_down(start, index);
    }

    fn sift_down(&mut self, start: usize, mut index: usize) {
        let priority = self.priorities[index];
        while index > start {
            let parent = (index - 1) >> 1;
            if self.priorities[parent] > priority {
                self.elements.swap(index, parent);
                self.priorities[index] = self.priorities[parent];
                index = parent;
            } else {
                break;
            }
        }
        self.priorities[index] = priority;
    }

    /// Recompute all priorities, dropping elements whose priority is `DROP`.
    pub fn reprioritize(&mut self) {
        let elements = std::mem::take(&mut self.elements);
        self.priorities.clear();
        for e in elements {
            let p = (self.priority_fn)(&e);
            if p == DROP {
                self.queued.remove(&(self.key_fn)(&e));
            } else {
                self.elements.push(e);
                self.priorities.push(p);
            }
        }
        for i in (0..self.elements.len() >> 1).rev() {
            self.sift_up(i);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    Idle,
    Loading,
    Loaded,
    Error,
    Empty,
}

/// Priority of a tile: highest zoom (smallest resolution) first, then
/// closest to the view center. Returns `DROP` when the tile is not wanted.
pub fn get_tile_priority(
    wanted: bool,
    view_center: [f64; 2],
    tile_center: [f64; 2],
    tile_resolution: f64,
) -> f64 {
    if !wanted {
        return DROP;
    }
    let dx = tile_center[0] - view_center[0];
    let dy = tile_center[1] - view_center[1];
    65536.0 * tile_resolution.ln() + (dx * dx + dy * dy).sqrt() / tile_resolution
}

/// Queue of tiles to load, tracking how many loads are in flight.
pub struct TileQueue {
    queue: PriorityQueue<String>,
    states: std::collections::HashMap<String, TileState>,
    loading: HashSet<String>,
}

impl TileQueue {
    /// `priority_fn` maps a tile key to its priority.
    pub fn new(priority_fn: impl FnMut(&String) -> f64 + 'static) -> Self {
        Self {
            queue: PriorityQueue::new(priority_fn, |k: &String| k.clone()),
            states: Default::default(),
            loading: HashSet::new(),
        }
    }

    pub fn enqueue(&mut self, key: &str, state: TileState) -> bool {
        let added = self.queue.enqueue(key.to_string());
        if added {
            self.states.insert(key.to_string(), state);
        }
        added
    }

    pub fn count(&self) -> usize {
        self.queue.count()
    }

    pub fn tiles_loading(&self) -> usize {
        self.loading.len()
    }

    /// Report a tile state change (cf. `handleTileChange`).
    pub fn handle_tile_change(&mut self, key: &str, state: TileState) {
        self.states.insert(key.to_string(), state);
        if matches!(
            state,
            TileState::Loaded | TileState::Error | TileState::Empty
        ) {
            self.loading.remove(key);
        }
    }

    /// Dequeue up to `max_new_loads` idle tiles while fewer than
    /// `max_total_loading` are loading; returns the keys to load.
    pub fn load_more_tiles(
        &mut self,
        max_total_loading: usize,
        max_new_loads: usize,
    ) -> Vec<String> {
        let mut started = Vec::new();
        while self.loading.len() < max_total_loading
            && started.len() < max_new_loads
            && self.queue.count() > 0
        {
            let key = self.queue.dequeue().unwrap();
            let idle = self.states.get(&key).copied() == Some(TileState::Idle);
            if idle && !self.loading.contains(&key) {
                self.loading.insert(key.clone());
                self.states.insert(key.clone(), TileState::Loading);
                started.push(key);
            }
        }
        started
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::rc::Rc;

    fn pq() -> PriorityQueue<(String, f64)> {
        PriorityQueue::new(|e: &(String, f64)| e.1, |e| e.0.clone())
    }

    #[test]
    fn dequeues_in_priority_order() {
        let mut q = pq();
        for (i, p) in [5.0, 1.0, 9.0, 3.0, 7.0, 2.0, 8.0].iter().enumerate() {
            assert!(q.enqueue((format!("k{i}"), *p)));
        }
        let mut out = Vec::new();
        while let Some(e) = q.dequeue() {
            out.push(e.1);
        }
        assert_eq!(out, vec![1.0, 2.0, 3.0, 5.0, 7.0, 8.0, 9.0]);
        assert!(q.is_empty());
    }

    #[test]
    fn drop_and_duplicates() {
        let mut q = pq();
        assert!(!q.enqueue(("a".into(), DROP)));
        assert!(q.enqueue(("b".into(), 1.0)));
        assert!(!q.enqueue(("b".into(), 2.0)));
        assert!(q.is_key_queued("b"));
        assert_eq!(q.count(), 1);
        q.dequeue();
        assert!(!q.is_key_queued("b"));
        assert_eq!(q.dequeue(), None);
    }

    #[test]
    fn reprioritize_reorders_and_drops() {
        let prios = Rc::new(RefCell::new(HashMap::<String, f64>::new()));
        let p = prios.clone();
        let mut q = PriorityQueue::new(
            move |k: &String| *p.borrow().get(k).unwrap(),
            |k: &String| k.clone(),
        );
        for (k, v) in [("a", 1.0), ("b", 2.0), ("c", 3.0), ("d", 4.0)] {
            prios.borrow_mut().insert(k.to_string(), v);
            q.enqueue(k.to_string());
        }
        prios.borrow_mut().insert("a".into(), 10.0);
        prios.borrow_mut().insert("b".into(), DROP);
        q.reprioritize();
        assert_eq!(q.count(), 3);
        assert!(!q.is_key_queued("b"));
        let order: Vec<String> = std::iter::from_fn(|| q.dequeue()).collect();
        assert_eq!(order, vec!["c", "d", "a"]);
    }

    #[test]
    fn tile_priority() {
        let c = [0.0, 0.0];
        assert_eq!(get_tile_priority(false, c, c, 1.0), DROP);
        // higher zoom (smaller resolution) wins over distance
        let hi = get_tile_priority(true, c, [1000.0, 0.0], 1.0);
        let lo = get_tile_priority(true, c, [0.0, 0.0], 2.0);
        assert!(hi < lo);
        // same zoom: nearer wins
        let near = get_tile_priority(true, c, [10.0, 0.0], 1.0);
        let far = get_tile_priority(true, c, [20.0, 0.0], 1.0);
        assert!(near < far);
    }

    #[test]
    fn load_more_tiles_respects_limits() {
        let mut q = TileQueue::new(|k: &String| k.parse::<f64>().unwrap());
        for k in ["3", "1", "2", "4"] {
            assert!(q.enqueue(k, TileState::Idle));
        }
        assert!(q.enqueue("0", TileState::Loaded));
        let first = q.load_more_tiles(2, 5);
        // "0" is dequeued first but is not idle so it is skipped
        assert_eq!(first, vec!["1", "2"]);
        assert_eq!(q.tiles_loading(), 2);
        assert!(q.load_more_tiles(2, 5).is_empty());
        q.handle_tile_change("1", TileState::Loaded);
        assert_eq!(q.tiles_loading(), 1);
        assert_eq!(q.load_more_tiles(2, 1), vec!["3"]);
        assert_eq!(q.count(), 1);
    }
}
