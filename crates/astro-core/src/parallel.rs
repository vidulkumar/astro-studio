//! Platform-neutral row-parallel iteration helper for desktop (`rayon`) and `wasm32`.

#[cfg(not(target_arch = "wasm32"))]
use rayon::prelude::*;

/// Iterates over mutable row slices of length `row_len` in parallel on native targets
/// and sequentially on `wasm32`.
pub fn par_for_each_row_mut<T, F>(buf: &mut [T], row_len: usize, f: F)
where
    T: Send,
    F: Fn(usize, &mut [T]) + Sync + Send,
{
    if row_len == 0 || buf.is_empty() {
        return;
    }

    #[cfg(not(target_arch = "wasm32"))]
    {
        buf.par_chunks_mut(row_len)
            .enumerate()
            .for_each(|(y, row)| f(y, row));
    }

    #[cfg(target_arch = "wasm32")]
    {
        for (y, row) in buf.chunks_mut(row_len).enumerate() {
            f(y, row);
        }
    }
}
