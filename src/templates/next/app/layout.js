export const metadata = { title: "It works" };

export default function Layout({ children }) {
  return (
    <html lang="en">
      <body style={{ margin: 0, minHeight: "100vh", display: "grid", placeItems: "center", font: "17px/1.6 system-ui, sans-serif", background: "#f7f5fc", color: "#2a1f45" }}>{children}</body>
    </html>
  );
}
