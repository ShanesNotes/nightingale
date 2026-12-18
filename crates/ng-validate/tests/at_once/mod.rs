//! The seam passes this file's host call only while its bytes hash to its entry in `tools/gate/paths.toml`, so
//! the file holds that call and nothing else.

pub fn both<A: Send, B>(scoped: impl FnOnce() -> A + Send, here: impl FnOnce() -> B) -> (A, B) {
    std::thread::scope(|threads| {
        let scoped = threads.spawn(scoped);
        let here = here();
        (scoped.join().expect("the scoped closure returns"), here)
    })
}
