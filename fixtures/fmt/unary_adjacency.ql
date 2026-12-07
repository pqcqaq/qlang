fn unary_adjacency(x: Int, p: *mut Int, b: Bool) {
    let address_of_address = & &x;
    let triple_address = & & &x;
    let deref_deref = * *p;
    let neg_neg = - -x;
    let not_not = ! !b;
    let mixed = & * p;
    let neg_deref = - *p;
}