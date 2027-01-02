- **A check asks for the type of an argument.** `must arg row is Ledger` holds where each way to the call gives it that type,
  references left aside. Where the type is a parameter of the function around, as in `fn save<T: Row>(row: T)`, each caller
  says which it is. Behind `dyn` the answer is "can't tell". The facts of a commit have a new form, so each is built once more
  before a check answers on it.
