# Security policy

## Report a vulnerability

Do not open a public issue. Report security vulnerabilities privately through
[GitHub private vulnerability reporting](https://github.com/zircote/dozenal/security/advisories/new).

## What this project can touch

The program reads standard input and writes standard output and standard error. It reads and writes only the files
that its options name.

Over HTTP, it opens the port that `--listen` names.

Who can read the audit log is left to you. It holds the names of callers.

HTTPS termination and connection limits are handled by the reverse proxy in front of the server.

Your own code can do more: it runs with all the rights of the program. Keep this section up to date.
