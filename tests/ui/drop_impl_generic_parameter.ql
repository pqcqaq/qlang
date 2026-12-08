// `Drop` cannot be implemented for a generic parameter itself: the parameter is
// replaced by every concrete type, so there is no single value to destroy when
// it leaves scope. Implement the destructor on the type that holds the parameter.
impl[T] Drop for T {
    fn drop(move self) -> Void {
        return
    }
}
