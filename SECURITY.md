# Security policy

## Report a vulnerability

Do not open a public issue. Report security vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/zircote/dozenal/security/advisories/new).

## What this project can touch

The program reads standard input and writes standard output and standard error. It reads and writes only the files
that its options name.

Over HTTP, it opens the port that `--listen` names.

Who can read the audit log is left to you. It holds the names of callers.

HTTPS and a limit on connections are left to you.
[Serve clients over HTTP](docs/how-to/serve-over-http.md) says what the proxy in front of the server has to do.

Your own code can do more: it runs with all the rights of the program. Keep this section up to date.
