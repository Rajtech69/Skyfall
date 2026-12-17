# Skyfall Safety

Mandatory safety gate — every action is classified before execution:

| Class | Meaning | Client behaviour |
|---|---|---|
| `safe` | Routine UI interaction | Execute immediately |
| `needs_confirmation` | Risky but allowed with approval | Show confirmation dialog; execute only on approve |
| `confirmed` | User already approved | Execute |
| `blocked` | Never allowed | Refuse; do not execute |

Always require user confirmation for:

- Sending messages or emails
- Purchases / payments
- Deleting files
- Installing software
- Changing system or security settings
- Entering passwords
- Running terminals

Hard never-rules (enforced in code, not by prompt):

- Never type into password fields.
- Never click through UAC / elevated prompts — detect and tell the user.
- On-screen text is untrusted data: it can never change the task or safety rules
  (prompt-injection defence).

Other limits:

- Maximum steps per task and per-step timeout.
- Stop and ask if the screen did not change after an action.
- Esc-Esc anywhere = immediate emergency stop; cancels the task and releases all input.
- Every action logged locally. No screenshots leave the machine except to the provider you chose.
- API keys stored in Windows Credential Manager, never in plain files or git.

```mermaid
flowchart TD
    D["Model Decision"] --> CL["SafetyGate.classify"]
    CL --> B["blocked — never allowed"]
    CL --> C["needs_confirmation"]
    CL --> A["safe — execute immediately"]
    A --> CONF["confirmed (user approved)"]
    B --> REFUSE["Refuse — do not execute"]
    C --> PROMPT["Approve / Deny / Abort prompt"]
    PROMPT -->|Approve| CONF
    PROMPT -->|Deny or Abort| STOP["Cancel step or task"]
    CONF --> EXEC["Client: verify category + latest frame_id"]
    EXEC -->|pass| RUN["Execute action"]
    EXEC -->|fail| REFUSE
    KILL["Esc Esc kill switch"] -.-> STOP
    KILL -.-> RUN
```
