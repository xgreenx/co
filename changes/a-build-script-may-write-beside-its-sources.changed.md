- **A crate whose build script writes beside its own sources is read:** each compile gets a fresh copy of the checkout,
  which goes afterwards. A crate whose committed file a script writes anew is named as not read, since what compiles is not
  the commit's text.
