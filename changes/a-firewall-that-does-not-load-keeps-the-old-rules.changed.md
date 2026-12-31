- **A build server whose new firewall does not load keeps the old rules in force.** The setup restarted the firewall's service, which
  took the old rules out first, so the machine was open until the next setup or start that went through.
