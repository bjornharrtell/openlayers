//! Array helpers (port of the needed parts of `ol/array.js`).

/// Index of the item in `arr` (sorted descending) nearest to `target`.
/// `direction` 0: closest; > 0: the next larger item; < 0: the next smaller.
pub fn linear_find_nearest(arr: &[f64], target: f64, direction: i32) -> usize {
    let n = arr.len();
    if n == 0 || arr[0] <= target {
        return 0;
    }
    if target <= arr[n - 1] {
        return n - 1;
    }
    if direction > 0 {
        for i in 1..n {
            if arr[i] < target {
                return i - 1;
            }
        }
    } else if direction < 0 {
        for i in 1..n {
            if arr[i] <= target {
                return i;
            }
        }
    } else {
        for i in 1..n {
            if arr[i] == target {
                return i;
            }
            if arr[i] < target {
                if arr[i - 1] - target < target - arr[i] {
                    return i - 1;
                }
                return i;
            }
        }
    }
    n - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest() {
        let a = [1000.0, 500.0, 100.0, 10.0];
        assert_eq!(linear_find_nearest(&a, 2000.0, 0), 0);
        assert_eq!(linear_find_nearest(&a, 1.0, 0), 3);
        assert_eq!(linear_find_nearest(&a, 500.0, 0), 1);
        assert_eq!(linear_find_nearest(&a, 400.0, 0), 1);
        assert_eq!(linear_find_nearest(&a, 200.0, 0), 2);
        assert_eq!(linear_find_nearest(&a, 200.0, 1), 1);
        assert_eq!(linear_find_nearest(&a, 200.0, -1), 2);
    }
}
