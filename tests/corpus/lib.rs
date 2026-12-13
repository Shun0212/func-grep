fn free() -> u32 { retry(1) }
impl Store { pub fn get(&self, key: &str) -> Option<&str> { self.map.get(key) } }
mod m { fn hidden() {} }
