- **`actions` of a profile in `aws.toml` names each call that its sessions may make, in place of `policies`:** what it does not
  name stays closed. A profile with both is refused, and so is a policy over the 2,048 characters that AWS takes.
