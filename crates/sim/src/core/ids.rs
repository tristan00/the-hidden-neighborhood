use crate::core::hash::{Hasher, StateHash};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntityId(pub u32);

impl StateHash for EntityId {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.0);
    }
}

#[derive(Clone, Debug)]
pub struct IdGen {
    next: u32,
}

impl Default for IdGen {
    fn default() -> Self {
        Self::new()
    }
}

impl IdGen {
    pub fn new() -> Self {
        IdGen { next: 1 }
    }
    pub fn alloc(&mut self) -> EntityId {
        let id = EntityId(self.next);
        self.next = self.next.checked_add(1).expect("entity id space exhausted");
        id
    }
}

impl StateHash for IdGen {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.next);
    }
}
