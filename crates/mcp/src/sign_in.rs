use crate::Error;

/// A sign-in that waits for the person. Open [`url`](Self::url) in their browser, or show it
/// when the program runs over SSH, then call [`finish`](Self::finish). Dropping it stops
/// listening and forgets the attempt.
#[derive(Debug)]
pub struct SignIn {
    server: String,
    url: String,
}

impl SignIn {
    pub fn server(&self) -> &str {
        &self.server
    }

    /// The page of the sign-in server.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The address the browser ended on, pasted by a person whose browser runs on another
    /// machine and can't reach this one. A wrong address is refused and the wait goes on.
    pub fn paste(&self, _address: &str) -> Result<(), Error> {
        Err(self.unfinished())
    }

    /// Wait until the browser comes back or an address is pasted, then get and save the tokens.
    pub async fn finish(&self) -> Result<(), Error> {
        Err(self.unfinished())
    }

    fn unfinished(&self) -> Error {
        Error::SignIn { server: self.server.clone(), reason: "this version can't sign in yet".into() }
    }
}
