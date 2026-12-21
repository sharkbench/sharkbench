FROM vreitech/docker-ldc:2-v1.43.0

WORKDIR /app
COPY . .

RUN dub build -b=release-nobounds --combined --compiler=ldc2

RUN chmod +x app

CMD ["./app"]
