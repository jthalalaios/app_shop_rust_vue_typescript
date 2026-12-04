# syntax=docker/dockerfile:1.7
#
# Production image of the Vue SPA: a static build served by unprivileged nginx (uid 101, :8080).
#
#   docker build -f deploy/docker/frontend.Dockerfile -t shop/frontend:<tag> .
#
# The SPA calls the API same-origin at /api/v1 (the gateway routes /api to the API), so one
# image works for every hostname and needs no CORS. Build with VITE_API_BASE_URL only if the
# API lives on another origin (and add that origin to connect-src in frontend-nginx.conf).

FROM node:22.23.4-alpine3.24 AS build
WORKDIR /app

COPY vue3-frontend/package.json vue3-frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund

COPY vue3-frontend/ ./
ARG VITE_API_BASE_URL=/api/v1
ENV VITE_API_BASE_URL=${VITE_API_BASE_URL}
# Type-checks (vue-tsc) and bundles
RUN npm run build

FROM nginxinc/nginx-unprivileged:1.31.4-alpine AS runtime
COPY deploy/docker/frontend-nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /app/dist /usr/share/nginx/html
EXPOSE 8080
