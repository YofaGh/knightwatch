// What the sign-in form says when the server refuses a login.
export function loginErrorMessage(status) {
  if (status === 401) return "Invalid username or password.";
  // the server's lockout: 5 failures from one address, kept for 15 minutes
  if (status === 429) return "Too many failed sign-ins, try again in 15 minutes.";
  return "Login failed. Please try again.";
}
