package com.example.api;

import javax.ws.rs.*;

@Path("/v3")
public class RootApi {
    @GET
    @Path("/health")
    public String health() { return "ok"; }

    @Path("/catalog")
    public Class<CatalogApi> catalog() { return CatalogApi.class; }

    @Path("/users")
    public Class<?> users() { return UsersApi.class; }

    @Path("/stats")
    public StatsApi stats() { return new StatsApi(); }

    @POST
    @Path("/echo")
    public EchoReply echo(String body) { return null; }
}
