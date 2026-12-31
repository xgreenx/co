- **A build server keeps its old firewall and sign-in settings where the new ones do not come into force.** They were taken away with
  the new ones, so the machine was open after its next start.
- **A new build server takes the old one's place also where its public key file is missing.** `ssh-keygen` that was cut off left only the
  private one, and each further `co server prepare` failed.
