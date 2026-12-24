fn main() {
    assert!(owner::INCREMENT_SIZE > 0);
    assert_eq!(owner::runtime_size(), owner::INCREMENT_SIZE);
    assert_eq!(owner::increment(std::hint::black_box(2)), 3);
}
