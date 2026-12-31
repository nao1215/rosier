# Quint, which checks the models. It and its packages run in here alone. scripts/models.py starts it
# without a network and with nothing of the computer but the models and a folder for what it writes.
# It runs once and ends, so a health check has nothing to watch.
FROM node:26-trixie-slim@sha256:a74d637856659a6f5bb7e8e815a0c9c0be1901711ae0d0279c1e8a53e8d0c27e
WORKDIR /quint
COPY package.json package-lock.json ./
RUN npm ci --ignore-scripts && npm cache clean --force
USER node
ENTRYPOINT ["node_modules/.bin/quint"]
