FROM node:24-bookworm-slim
WORKDIR /app
COPY package.json ./
RUN npm install
COPY *.ts ./
USER node
CMD ["node", "server.ts"]
