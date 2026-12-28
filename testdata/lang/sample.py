"""A service, a handler that calls it, and a function handed on."""

from app.models import Order


class Service:
    def __init__(self, repo):
        self.repo = repo

    def user_id(self, order: Order) -> str:
        return self.repo.find(order.id)


def run(f, n):
    return f()


def handle(service: Service):
    total = run(service.user_id, 1)
    return Order(total)
