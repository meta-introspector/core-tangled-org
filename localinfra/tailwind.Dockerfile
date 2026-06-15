FROM node:22-alpine

WORKDIR /deps

RUN npm install --no-save \
      tailwindcss@3.4.17 \
      @tailwindcss/typography@0.5.16 \
      tailwindcss-animated@1.1.2

ENV BROWSERSLIST_IGNORE_OLD_DATA=true
ENV NODE_PATH=/deps/node_modules

WORKDIR /build

ENTRYPOINT ["/deps/node_modules/.bin/tailwindcss"]
