struct Pair {
    left: Int,
    right: Int,
}

struct Packet {
    pair: Pair,
    values: [Int; 2],
}

fn combine(pair: Pair, values: [Int; 2]) -> Int {
    return pair.left + pair.right + values[0] + values[1]
}

fn nested(packet: Packet) -> Int {
    return packet.pair.left + packet.pair.right + packet.values[0] + packet.values[1]
}

fn main() -> Int {
    let first = combine(Pair { left: 1, right: 2 }, [3, 4])

    let second_task = go combine(Pair { left: 5, right: 6 }, [7, 8])
    let second = second_task.join()

    let third = nested(Packet {
        pair: Pair { left: 9, right: 10 },
        values: [11, 12],
    })

    let fourth_task = go nested(Packet {
        pair: Pair { left: 13, right: 14 },
        values: [15, 16],
    })
    let fourth = fourth_task.join()

    return first + second + third + fourth
}
