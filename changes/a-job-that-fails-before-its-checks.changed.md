- **A push goes out unchecked only where the other machine gave no answer:** a job whose own script fails before one of its checks
  began counts as failed for that check, and the push stays here. Its log says the script's end code and last lines. A
  script that fails after its last check leaves each check the end that it had.
