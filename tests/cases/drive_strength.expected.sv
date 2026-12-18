module m;
  assign (weak0, weak1)      io = en ? v : 1'bz;
  assign (strong0, pull1) #1 o  = i;
  assign                     x  = y;
endmodule
