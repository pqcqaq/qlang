// The consumer only imports the type. `push` and `len` reach `bag` because they
// are public methods of `dep.Bag`, not because the consumer names them.
pub struct Bag {
    pub value: Int,
}

impl Bag {
    pub fn push(var self, amount: Int) -> Void {
        self.value = self.value + amount
        return
    }

    pub fn len(&self) -> Int {
        return self.value
    }
}
