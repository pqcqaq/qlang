extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

struct Node {
    next: *mut Node,
    value: Int,
}

fn node_new(value: Int, next: *mut Node) -> *mut Node {
    let raw: *mut U8 = unsafe { malloc(16) }
    let node: *mut Node = raw as *mut Node
    unsafe {
        (*node).value = value;
        (*node).next = next;
    }
    return node
}

fn node_value(node: *mut Node) -> Int {
    return unsafe { (*node).value }
}

fn node_next(node: *mut Node) -> *mut Node {
    return unsafe { (*node).next }
}

fn node_set_next(node: *mut Node, next: *mut Node) -> Int {
    unsafe {
        (*node).next = next;
    }
    return 0
}

fn main() -> Int {
    let empty: *mut Node = none
    let first: *mut Node = node_new(11, empty)
    let second: *mut Node = node_new(22, first)
    // Reading back through the pointer must see both nodes the way they were
    // written, and the link must be the node itself, not a copy of its value.
    if node_value(second) != 22 {
        return 1
    }
    let linked: *mut Node = node_next(second)
    if linked != first {
        return 2
    }
    if node_value(linked) != 11 {
        return 3
    }
    if node_next(linked) != empty {
        return 4
    }
    // Writing through a field pointer reaches the node the link points at.
    if node_set_next(linked, second) != 0 {
        return 5
    }
    if node_next(node_next(second)) != second {
        return 6
    }
    // A by-value copy of a recursive type carries its fields with it.
    let copied: Node = unsafe { *first }
    if copied.value != 11 || copied.next != second {
        return 7
    }
    unsafe {
        free(first as *mut U8);
        free(second as *mut U8);
    }
    return 42
}
