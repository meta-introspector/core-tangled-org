# Development only. Not for production use.
FROM alpine:3.22 AS source
ARG OZONE_REPO=https://tangled.org/oppi.li/ozone.git
ARG OZONE_REF=customized
RUN apk add --no-cache git \
    && git clone --depth 1 --branch "$OZONE_REF" "$OZONE_REPO" /ozone

FROM node:22.23.2-alpine3.23 AS build
WORKDIR /usr/src/ozone
RUN corepack enable
COPY --from=source /ozone ./
RUN yarn
# next inlines NEXT_PUBLIC_* into the client bundle, so they're set at build time
ENV NEXT_PUBLIC_OZONE_PUBLIC_URL=https://ozone.tngl.boltless.dev \
    NEXT_PUBLIC_OZONE_DISABLE_SERVICE_ACCOUNT_CHECK=true \
    NEXT_PUBLIC_PLC_DIRECTORY_URL=https://plc.tngl.boltless.dev \
    NEXT_PUBLIC_HANDLE_RESOLVER_URL=https://pds.tngl.boltless.dev \
    NEXT_PUBLIC_TANGLED_API_URL=https://bobbin.tngl.boltless.dev \
    NEXT_PUBLIC_TANGLED_APP_URL=https://web.tngl.boltless.dev
RUN yarn build
RUN rm -rf node_modules .next/cache
RUN mv service/package.json package.json && mv service/yarn.lock yarn.lock
RUN yarn

FROM node:22.23.2-alpine3.23
RUN apk add --update dumb-init
ENV TZ=Etc/UTC
WORKDIR /usr/src/ozone
COPY --from=build /usr/src/ozone /usr/src/ozone
RUN chown -R node:node .
ENTRYPOINT ["dumb-init", "--"]
EXPOSE 3000
ENV OZONE_PORT=3000
ENV NODE_ENV=production
USER node
CMD ["node", "./service"]
