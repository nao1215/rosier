# Quint, which checks the models. It and its packages run in here alone. scripts/models.py starts it
# without a network and with nothing of the computer but the models and a folder for what it writes.
# It runs once and ends, so a health check has nothing to watch.
FROM node:24-trixie-slim@sha256:fc3d17e5f2086c620cceb5410af6a7b1e44e6e3079865fbd991101784c896fe6
WORKDIR /quint
COPY package.json package-lock.json ./
RUN npm ci --ignore-scripts && npm cache clean --force
USER node
ENTRYPOINT ["node_modules/.bin/quint"]
