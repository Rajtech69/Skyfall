# Security

Skyfall is a computer-use agent: it can see your screen and control your mouse
and keyboard. It is built to be safe by default, but please report anything
that isn't.

## Reporting a vulnerability

Email sksahorajali36@gmail.com with:

- what you found and where (crate/file),
- the smallest reproduction you have,
- the impact: what an attacker could make Skyfall do.

Please do not open a public issue for anything that lets an action bypass the
safety gate, reach the network beyond the configured provider, or escape the
loopback-only brain server. You'll get a reply within a few days.

## The security model in one paragraph

The brain is a loopback-only WebSocket server with a per-session token that
never touches disk. Every message is schema-validated. The safety gate
classifies every action (password fields and UAC prompts are hard-blocked;
payments, messages, installs, settings, terminal input and deletes need
explicit confirmation), and the client independently refuses anything the
gate did not clear. On-screen text is untrusted data and can never alter the
task or the rules. API keys live in Windows Credential Manager.

See [docs/SAFETY.md](docs/SAFETY.md) for the full rules.
