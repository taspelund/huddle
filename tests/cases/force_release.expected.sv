module m;
  initial begin
    force a.b = 1;
    release a.b;
    force x = y + 1;
    assign q = r;
    deassign q;
  end
endmodule
