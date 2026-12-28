# The billing service.
FROM rust:1.90 AS build
ARG PROFILE=release
WORKDIR /app
COPY . .
RUN cargo build --profile "$PROFILE" && strip target/billing

FROM debian:stable-slim
ENV PORT=8080
COPY --from=build /app/target/billing /usr/bin/
EXPOSE 8080
CMD ["billing", "--serve"]
