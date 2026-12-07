fn closures() {
    let typed = (value: Int) => value + 1;
    let moved = move (value: Int) => value;
    let nested = (outer: Int) => (inner: Int) => outer + inner;
    let block_body = (value: Int) => {
        let doubled = value * 2;
        doubled
    };
    let call = ((flag: Bool) => flag)(true);
    let called_typed = ((value: Int) => value)(1);
}