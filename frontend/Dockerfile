# ==============================================================================
# Build stage
# ==============================================================================
# Images are pinned by digest: a tag can move to other content. Dependabot
# (docker) updates tag and digest together.
FROM node:26.14.0-alpine@sha256:454d0b047f8c94058fee4e5c4c05c6ff84eb61989321c334cbb6f343f295a9eb AS build

WORKDIR /app

COPY package.json package-lock.json ./
# --ignore-scripts: `quasar prepare` (postinstall) needs the sources, it runs
# again as part of `quasar build` below.
RUN npm ci --ignore-scripts

COPY . .
RUN npm run build

# ==============================================================================
# Production stage: unprivileged nginx on 8080
# ==============================================================================
FROM nginx/nginx-unprivileged:stable-alpine-slim@sha256:bb9e3d088ffe714630d4b7bc8f76dd27dd905b24c4436819069555db5fd81e00

# The alpine base lags Alpine's package repo: take every fixed package.
USER root
RUN apk upgrade --no-cache
USER 101

RUN rm /etc/nginx/conf.d/default.conf
COPY nginx.conf /etc/nginx/nginx.conf
COPY --from=build /app/dist/spa /usr/share/nginx/html

EXPOSE 8080
CMD ["nginx", "-g", "daemon off;"]

HEALTHCHECK --interval=30s --timeout=3s CMD wget -qO- http://127.0.0.1:8080/ready || exit 1
