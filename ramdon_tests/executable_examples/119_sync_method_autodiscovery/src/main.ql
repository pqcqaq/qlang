use dep.Bag

fn main() -> Int {
    var bag: Bag = Bag { value: 0 }
    bag.push(7)
    bag.push(9)
    if bag.len() != 16 {
        return 1
    }
    return bag.len()
}
