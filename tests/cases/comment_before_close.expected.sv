module m;
  typedef struct packed {
    logic a;  /* c */
  } t;
  assign x = f(
    aaaaaaaaaaaaaaaaaa, bbbbbbbbb  /* c */
  );
  assign y = f(a, b /* c */);
endmodule
