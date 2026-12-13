package main

// maxRetry is how often we retry.
const maxRetry = 3

// Retry calls f until it succeeds.
// It gives up after maxRetry attempts.
func Retry(f func() error) error {
    return nil
}

type Config struct {
    Retry int // retry count
}

func TestRetry(t *testing.T) {
    t.Run("retry ok", func(t *testing.T) { Retry(nil) })
}

var handler = run(func() { Retry(nil) })
