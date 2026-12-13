package main

func Hello() string { return "hi" }

func (s *Server) Start() error {
    return retry(s.listen)
}
