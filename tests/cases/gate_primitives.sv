module m;
  and g1 (o, a, b);
  nand #1 (o2, a, b);
  bufif0 (weak0, strong1) g2 (o3, a, en);
  not (y, a);
  or  #(1, 2)  g3 (p, a, b), g4 (q, c, d);
  pullup (weak1) p1 (w);
  nmos n1 [3:0] (out, data, ctl);
endmodule
