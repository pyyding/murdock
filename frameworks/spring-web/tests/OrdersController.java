package com.example.shop.api.v1;

import org.springframework.scheduling.annotation.Scheduled;
import org.springframework.web.bind.annotation.*;

@RestController
@RequestMapping("/v1/orders")
public class OrdersController {
    @PostMapping
    public Order create(@RequestBody CreateOrder req) { return null; }

    @GetMapping("/{id}")
    public Order get(@PathVariable long id) { return null; }

    @RequestMapping(value = "/{id}", method = RequestMethod.DELETE)
    public void delete(@PathVariable long id) {}

    @Scheduled(cron = "0 0 2 * * *")
    public void nightlyInvoice() {}

    @KafkaListener(topics = "orders")
    public void onOrder(String body) {}

    public void helper() {}
}
