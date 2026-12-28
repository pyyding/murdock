// A service, a handler that calls it, and a function handed on.
package app

import "fmt"

type Service struct {
	repo Repo
}

func NewService(repo Repo) *Service {
	return &Service{repo: repo}
}

func (s *Service) UserID(id int) string {
	return s.repo.Find(id)
}

func run(f func() string) string {
	return f()
}

func Handle(s *Service) {
	fmt.Println(run(func() string { return s.UserID(1) }))
}
